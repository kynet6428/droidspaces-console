import React, { useCallback, useEffect, useRef, useState } from 'react';
import { Terminal as XTerm } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { WebLinksAddon } from '@xterm/addon-web-links';
import '@xterm/xterm/css/xterm.css';
import {
  ArrowLeft,
  BookMarked,
  FolderOpen,
  Keyboard,
  Plus,
  RefreshCw,
  Wifi,
  X,
} from 'lucide-react';
import { ContainerInfo, SessionInfo, Snippet, terminalWsUrl } from '../api/client';
import { MobileKeybar } from './MobileKeybar';
import { SnippetDrawer } from './SnippetDrawer';

interface TerminalWorkspaceProps {
  sessions: SessionInfo[];
  activeSessionId: string;
  containers: ContainerInfo[];
  snippets: Snippet[];
  onSelectSession: (id: string) => void;
  onCreateSession: (container: string, user?: string) => void;
  onCloseSession: (id: string) => void;
  onBackHome: () => void;
  onOpenFiles: (container: string) => void;
  onOpenNetwork: () => void;
  onRefreshSnippets: () => void;
  onRefreshSessions: () => void;
}

type ConnState = 'connecting' | 'connected' | 'reconnecting' | 'exited';

export const TerminalWorkspace: React.FC<TerminalWorkspaceProps> = ({
  sessions,
  activeSessionId,
  containers,
  snippets,
  onSelectSession,
  onCreateSession,
  onCloseSession,
  onBackHome,
  onOpenFiles,
  onOpenNetwork,
  onRefreshSnippets,
  onRefreshSessions,
}) => {
  const activeSession = sessions.find((s) => s.id === activeSessionId) ?? sessions[0] ?? null;
  const hostRef = useRef<HTMLDivElement | null>(null);
  const termRef = useRef<XTerm | null>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const ctrlStickyRef = useRef(false);
  const altStickyRef = useRef(false);

  const [connState, setConnState] = useState<ConnState>('connecting');
  const [exitCode, setExitCode] = useState<number | null>(null);
  const [ctrlSticky, setCtrlSticky] = useState(false);
  const [altSticky, setAltSticky] = useState(false);
  const [showKeybar, setShowKeybar] = useState<boolean>(() =>
    typeof window !== 'undefined' ? window.innerWidth <= 960 || 'ontouchstart' in window : true,
  );
  const [snippetsOpen, setSnippetsOpen] = useState(false);
  const [newTabOpen, setNewTabOpen] = useState(false);
  const [viewportHeight, setViewportHeight] = useState<number | null>(null);

  useEffect(() => {
    ctrlStickyRef.current = ctrlSticky;
  }, [ctrlSticky]);

  useEffect(() => {
    altStickyRef.current = altSticky;
  }, [altSticky]);

  // Track visualViewport height so mobile virtual keyboards never obscure the prompt
  useEffect(() => {
    const vv = window.visualViewport;
    if (!vv) return;
    const sync = () => {
      setViewportHeight(Math.round(vv.height));
      requestAnimationFrame(() => {
        fitRef.current?.fit();
      });
    };
    sync();
    vv.addEventListener('resize', sync);
    vv.addEventListener('scroll', sync);
    return () => {
      vv.removeEventListener('resize', sync);
      vv.removeEventListener('scroll', sync);
    };
  }, []);

  const sendBytes = useCallback((text: string) => {
    const ws = wsRef.current;
    if (!ws || ws.readyState !== WebSocket.OPEN) return;
    const encoded = new TextEncoder().encode(text);
    ws.send(encoded);
  }, []);

  const sendResize = useCallback(() => {
    const term = termRef.current;
    const ws = wsRef.current;
    if (!term || !ws || ws.readyState !== WebSocket.OPEN) return;
    ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }));
  }, []);

  useEffect(() => {
    if (!activeSession || !hostRef.current) return;

    const containerEl = hostRef.current;
    containerEl.innerHTML = '';

    const term = new XTerm({
      cursorBlink: true,
      fontSize: window.innerWidth <= 640 ? 13 : 14,
      fontFamily:
        "'JetBrains Mono', 'Cascadia Code', 'Fira Code', Menlo, Consolas, 'Liberation Mono', monospace",
      scrollback: 5000,
      theme: {
        background: '#090d16',
        foreground: '#e5edf7',
        cursor: '#38bdf8',
        cursorAccent: '#090d16',
        selectionBackground: 'rgba(56, 189, 248, 0.28)',
        black: '#111827',
        red: '#f87171',
        green: '#34d399',
        yellow: '#fbbf24',
        blue: '#60a5fa',
        magenta: '#c084fc',
        cyan: '#22d3ee',
        white: '#e5e7eb',
        brightBlack: '#6b7280',
        brightRed: '#fca5a5',
        brightGreen: '#6ee7b7',
        brightYellow: '#fde68a',
        brightBlue: '#93c5fd',
        brightMagenta: '#d8b4fe',
        brightCyan: '#67e8f9',
        brightWhite: '#ffffff',
      },
    });

    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    term.loadAddon(new WebLinksAddon());
    term.open(containerEl);
    fitAddon.fit();
    term.focus();

    termRef.current = term;
    fitRef.current = fitAddon;

    const dataDisposable = term.onData((raw) => {
      let out = raw;
      if (ctrlStickyRef.current && out.length === 1) {
        const upper = out.toUpperCase().charCodeAt(0);
        if (upper >= 64 && upper <= 95) {
          out = String.fromCharCode(upper - 64);
        }
        setCtrlSticky(false);
      }
      if (altStickyRef.current && out.length > 0) {
        out = `\x1b${out}`;
        setAltSticky(false);
      }
      sendBytes(out);
    });

    let disposed = false;
    let reconnectTimer: number | null = null;
    let attempt = 0;

    const connect = () => {
      if (disposed) return;
      setConnState(attempt === 0 ? 'connecting' : 'reconnecting');
      const ws = new WebSocket(terminalWsUrl(activeSession.id));
      ws.binaryType = 'arraybuffer';
      wsRef.current = ws;

      ws.onopen = () => {
        if (disposed) {
          ws.close();
          return;
        }
        attempt = 0;
        setConnState('connected');
        // Reset terminal before backend replays the Ring Buffer snapshot so reconnects never duplicate text
        term.reset();
        fitAddon.fit();
        ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }));
      };

      ws.onmessage = (ev) => {
        if (typeof ev.data === 'string') {
          try {
            const msg = JSON.parse(ev.data) as {
              type: string;
              running?: boolean;
              exit_code?: number | null;
              code?: number | null;
            };
            if (msg.type === 'ready' && msg.running === false) {
              setConnState('exited');
              setExitCode(msg.exit_code ?? null);
            } else if (msg.type === 'exit') {
              setConnState('exited');
              setExitCode(msg.code ?? null);
              term.writeln(
                `\r\n\x1b[33m[会话已退出，exit code: ${msg.code ?? 'unknown'}]\x1b[0m`,
              );
              onRefreshSessions();
            }
          } catch {
            term.write(ev.data);
          }
        } else if (ev.data instanceof ArrayBuffer) {
          term.write(new Uint8Array(ev.data));
        }
      };

      ws.onclose = () => {
        if (disposed) return;
        setConnState((prev) => {
          if (prev === 'exited') return 'exited';
          attempt += 1;
          const delay = Math.min(1000 * attempt, 5000);
          reconnectTimer = window.setTimeout(connect, delay);
          return 'reconnecting';
        });
      };

      ws.onerror = () => {
        ws.close();
      };
    };

    connect();

    const resizeObserver = new ResizeObserver(() => {
      fitAddon.fit();
      sendResize();
    });
    resizeObserver.observe(containerEl);

    return () => {
      disposed = true;
      if (reconnectTimer !== null) {
        window.clearTimeout(reconnectTimer);
      }
      resizeObserver.disconnect();
      dataDisposable.dispose();
      wsRef.current?.close();
      wsRef.current = null;
      term.dispose();
      termRef.current = null;
      fitRef.current = null;
    };
  }, [activeSession?.id, sendBytes, sendResize, onRefreshSessions]);

  useEffect(() => {
    const t = window.setTimeout(() => {
      fitRef.current?.fit();
      sendResize();
    }, 60);
    return () => window.clearTimeout(t);
  }, [showKeybar, sendResize]);

  const handlePaste = async () => {
    try {
      const text = await navigator.clipboard.readText();
      if (text) {
        sendBytes(text);
        termRef.current?.focus();
      }
    } catch {
      // Clipboard API requires user gesture or secure context on some browsers
    }
  };

  const handleSnippetExec = (command: string, autoEnter: boolean) => {
    sendBytes(autoEnter ? `${command}\r` : command);
    termRef.current?.focus();
  };

  return (
    <div
      className="terminal-shell"
      style={viewportHeight ? { height: `${viewportHeight}px` } : undefined}
    >
      {/* Top Multi-Tab Bar */}
      <header className="term-topbar">
        <button type="button" className="btn btn-icon" onClick={onBackHome} title="返回容器首页">
          <ArrowLeft size={16} />
        </button>

        <div className="term-tabs" role="tablist">
          {sessions.map((s) => {
            const isActive = activeSession?.id === s.id;
            return (
              <div
                key={s.id}
                role="tab"
                aria-selected={isActive}
                className={`term-tab ${isActive ? 'active' : ''}`}
                onClick={() => onSelectSession(s.id)}
              >
                <span className={`dot ${s.running ? 'dot-live' : 'dot-dead'}`} />
                <span className="term-tab-label">
                  {s.user}@{s.container}
                </span>
                <button
                  type="button"
                  className="term-tab-close"
                  onClick={(e) => {
                    e.stopPropagation();
                    onCloseSession(s.id);
                  }}
                  title="结束该终端会话"
                >
                  <X size={13} />
                </button>
              </div>
            );
          })}

          <div className="new-tab-wrap">
            <button
              type="button"
              className="btn btn-icon sm"
              onClick={() => setNewTabOpen((v) => !v)}
              title="新建容器终端标签"
            >
              <Plus size={15} />
            </button>
            {newTabOpen && (
              <div className="user-popover left">
                <div className="popover-title">新建终端标签</div>
                {containers.length === 0 ? (
                  <div className="popover-loading">无运行中容器</div>
                ) : (
                  containers.map((c) => (
                    <button
                      key={c.name}
                      type="button"
                      className="popover-item"
                      onClick={() => {
                        setNewTabOpen(false);
                        onCreateSession(c.name, 'root');
                      }}
                    >
                      <span className="dot dot-live" />
                      <span>{c.name} (root)</span>
                    </button>
                  ))
                )}
              </div>
            )}
          </div>
        </div>

        <div className="term-top-actions">
          {activeSession && (
            <button
              type="button"
              className="btn btn-icon"
              onClick={() => onOpenFiles(activeSession.container)}
              title="打开当前容器文件管理"
            >
              <FolderOpen size={16} />
            </button>
          )}
          <button
            type="button"
            className="btn btn-icon"
            onClick={() => setSnippetsOpen(true)}
            title="快捷命令片段"
          >
            <BookMarked size={16} />
          </button>
          <button
            type="button"
            className={`btn btn-icon ${showKeybar ? 'active' : ''}`}
            onClick={() => setShowKeybar((v) => !v)}
            title="显示/隐藏虚拟快捷键栏"
          >
            <Keyboard size={16} />
          </button>
          <button
            type="button"
            className="btn btn-icon"
            onClick={onOpenNetwork}
            title="电脑直连地址与局域网开关"
          >
            <Wifi size={16} />
          </button>
        </div>
      </header>

      {/* Connection Status Strip */}
      {connState !== 'connected' && (
        <div className={`conn-banner conn-${connState}`}>
          {connState === 'connecting' && <span>正在连接容器终端...</span>}
          {connState === 'reconnecting' && (
            <>
              <RefreshCw size={13} className="spin" />
              <span>连接已断开，正在自动重连并恢复后台会话...</span>
            </>
          )}
          {connState === 'exited' && (
            <>
              <span>终端进程已结束 (exit {exitCode ?? '-'})</span>
              {activeSession && (
                <button
                  type="button"
                  className="btn btn-xs btn-primary"
                  onClick={() => onCreateSession(activeSession.container, activeSession.user)}
                >
                  重新打开终端
                </button>
              )}
            </>
          )}
        </div>
      )}

      {/* Main xterm.js Canvas */}
      <div
        className="term-stage"
        ref={hostRef}
        onClick={() => termRef.current?.focus()}
      />

      {/* Mobile / Touch Virtual Keybar */}
      {showKeybar && (
        <MobileKeybar
          ctrlSticky={ctrlSticky}
          altSticky={altSticky}
          onToggleCtrl={() => setCtrlSticky((v) => !v)}
          onToggleAlt={() => setAltSticky((v) => !v)}
          onSendRaw={(seq) => {
            sendBytes(seq);
            termRef.current?.focus();
          }}
          onPaste={handlePaste}
          onOpenSnippets={() => setSnippetsOpen(true)}
        />
      )}

      <SnippetDrawer
        open={snippetsOpen}
        snippets={snippets}
        onClose={() => setSnippetsOpen(false)}
        onRefresh={onRefreshSnippets}
        onExecute={handleSnippetExec}
      />
    </div>
  );
};
