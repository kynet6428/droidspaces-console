import React, { useState } from 'react';
import {
  Activity,
  ChevronDown,
  Copy,
  Check,
  FolderOpen,
  Globe,
  KeyRound,
  Lock,
  Play,
  RefreshCw,
  Server,
  Settings,
  Terminal,
  User,
  Wifi,
  WifiOff,
  X,
} from 'lucide-react';
import {
  api,
  ContainerInfo,
  NetworkStatus,
  SessionInfo,
  ShowResponse,
} from '../api/client';

interface ContainerListProps {
  containersData: ShowResponse | null;
  sessions: SessionInfo[];
  network: NetworkStatus | null;
  loading: boolean;
  error: string | null;
  onRefresh: () => void;
  onOpenTerminal: (container: string, user?: string) => void;
  onResumeSession: (sessionId: string) => void;
  onCloseSession: (sessionId: string) => void;
  onOpenFiles: (container: string) => void;
  onOpenNetwork: () => void;
}

export const ContainerList: React.FC<ContainerListProps> = ({
  containersData,
  sessions,
  network,
  loading,
  error,
  onRefresh,
  onOpenTerminal,
  onResumeSession,
  onCloseSession,
  onOpenFiles,
  onOpenNetwork,
}) => {
  const [userMenuTarget, setUserMenuTarget] = useState<string | null>(null);
  const [userOptions, setUserOptions] = useState<Record<string, string[]>>({});
  const [loadingUsers, setLoadingUsers] = useState<string | null>(null);
  const [copiedUrl, setCopiedUrl] = useState(false);

  const primaryLan = network?.lan_interfaces[0] ?? null;
  const hostRamGb = containersData?.ram_total_kb
    ? `${(containersData.ram_total_kb / (1024 * 1024)).toFixed(1)} GB`
    : null;

  const toggleUserMenu = async (containerName: string) => {
    if (userMenuTarget === containerName) {
      setUserMenuTarget(null);
      return;
    }
    setUserMenuTarget(containerName);
    if (!userOptions[containerName]) {
      setLoadingUsers(containerName);
      try {
        const res = await api.listContainerUsers(containerName);
        setUserOptions((prev) => ({ ...prev, [containerName]: res.users }));
      } catch {
        setUserOptions((prev) => ({ ...prev, [containerName]: ['root'] }));
      } finally {
        setLoadingUsers(null);
      }
    }
  };

  const copyLanUrl = async (url: string) => {
    try {
      await navigator.clipboard.writeText(url);
      setCopiedUrl(true);
      setTimeout(() => setCopiedUrl(false), 1800);
    } catch {
      // Fallback ignored
    }
  };

  const running = containersData?.running ?? [];

  return (
    <div className="home-shell">
      <header className="topbar">
        <div className="topbar-left">
          <div className="brand-badge sm">
            <Terminal size={18} />
          </div>
          <div className="brand-copy">
            <div className="brand-title">
              <span>DS Console</span>
              {containersData?.mock_mode && <span className="tag tag-warn">MOCK</span>}
            </div>
            <div className="brand-sub">
              {running.length} 运行中
              {containersData ? ` / ${containersData.total} 容器` : ''}
              {hostRamGb ? ` · ${hostRamGb}` : ''}
            </div>
          </div>
        </div>

        <div className="topbar-actions">
          <button
            type="button"
            className={`btn btn-pill ${network?.lan_enabled ? 'btn-lan-on' : 'btn-ghost'}`}
            onClick={onOpenNetwork}
            title="电脑网页访问与密码设置"
          >
            {network?.lan_enabled ? <Wifi size={14} /> : <WifiOff size={14} />}
            <span>{network?.lan_enabled ? '局域网' : '仅本机'}</span>
          </button>

          <button
            type="button"
            className="btn btn-icon"
            onClick={onOpenNetwork}
            title="密码与网络设置"
          >
            <Settings size={16} />
          </button>

          <button
            type="button"
            className="btn btn-icon"
            onClick={onRefresh}
            disabled={loading}
            title="刷新容器列表"
          >
            <RefreshCw size={16} className={loading ? 'spin' : ''} />
          </button>
        </div>
      </header>

      <main className="home-main">
        {/* Prominent PC Browser Access Bar */}
        {network && (
          <section className="lan-banner">
            <div className="lan-banner-info">
              <Globe size={17} className={network.lan_enabled ? 'text-accent' : 'text-muted'} />
              <div className="lan-banner-text">
                {network.lan_enabled ? (
                  <>
                    <span className="lan-label">电脑浏览器直连</span>
                    <div className="lan-url-row">
                      <code className="lan-url">
                        {primaryLan ? primaryLan.url : `http://<手机IP>:${network.port}`}
                      </code>
                      {primaryLan && <span className="iface-chip">{primaryLan.interface}</span>}
                    </div>
                  </>
                ) : (
                  <>
                    <span className="lan-label">局域网访问已关闭（仅本机 127.0.0.1）</span>
                    <span className="lan-hint-inline">在设置中开启后即可用电脑浏览器直连</span>
                  </>
                )}
              </div>
            </div>
            <div className="lan-banner-actions">
              {network.lan_enabled && primaryLan && (
                <button
                  type="button"
                  className="btn btn-sm btn-ghost"
                  onClick={() => copyLanUrl(primaryLan.url)}
                >
                  {copiedUrl ? <Check size={14} /> : <Copy size={14} />}
                  <span>{copiedUrl ? '已复制' : '复制地址'}</span>
                </button>
              )}
              <button type="button" className="btn btn-sm btn-secondary" onClick={onOpenNetwork}>
                <KeyRound size={14} />
                <span>配对码</span>
              </button>
              <button type="button" className="btn btn-sm btn-secondary" onClick={onOpenNetwork}>
                <Lock size={14} />
                <span>改密码 / 设置</span>
              </button>
            </div>
          </section>
        )}

        {/* Active Background Sessions Strip */}
        {sessions.length > 0 && (
          <section className="section-block">
            <div className="section-header">
              <h2>
                <Activity size={16} />
                后台保活终端 ({sessions.length})
              </h2>
            </div>
            <div className="session-chips">
              {sessions.map((s) => (
                <div key={s.id} className="session-chip">
                  <button
                    type="button"
                    className="session-chip-main"
                    onClick={() => onResumeSession(s.id)}
                  >
                    <span className={`dot ${s.running ? 'dot-live' : 'dot-dead'}`} />
                    <span className="session-chip-title">
                      {s.user}@{s.container}
                    </span>
                    <span className="session-chip-meta">
                      {s.running ? '点击恢复' : `已退出 (${s.exit_code ?? '-'})`}
                    </span>
                  </button>
                  <button
                    type="button"
                    className="session-chip-close"
                    onClick={() => onCloseSession(s.id)}
                    title="关闭会话"
                  >
                    <X size={13} />
                  </button>
                </div>
              ))}
            </div>
          </section>
        )}

        {/* Running Containers Grid */}
        <section className="section-block">
          <div className="section-header">
            <h2>
              <Server size={16} />
              已开机容器
            </h2>
          </div>

          {error && <div className="error-banner">{error}</div>}

          {!loading && running.length === 0 ? (
            <div className="empty-card">
              <Server size={36} className="text-muted" />
              <h3>当前没有正在运行的容器</h3>
              <p>
                请在 Droidspaces 中启动容器后点击右上角刷新，首页会自动列出所有已开机容器供一键调试。
              </p>
              <button type="button" className="btn btn-secondary" onClick={onRefresh}>
                <RefreshCw size={15} />
                立即刷新
              </button>
            </div>
          ) : (
            <div className="container-grid">
              {running.map((c: ContainerInfo) => {
                const containerSessions = sessions.filter((s) => s.container === c.name);
                const menuOpen = userMenuTarget === c.name;
                const users = userOptions[c.name] ?? ['root'];

                return (
                  <article key={c.name} className="container-card">
                    <div className="card-head">
                      <div className="card-title-row">
                        <span className="dot dot-live" />
                        <h3>{c.name}</h3>
                        {c.distribution && <span className="distro-pill">{c.distribution}</span>}
                      </div>
                      {c.uptime && <span className="uptime-badge">{c.uptime}</span>}
                    </div>

                    <div className="metrics-grid">
                      <div className="metric-item">
                        <span className="metric-label">IP 地址</span>
                        <span className="metric-val mono">{c.ip ?? '—'}</span>
                      </div>
                      <div className="metric-item">
                        <span className="metric-label">CPU</span>
                        <span className="metric-val mono">{c.cpu_usage ?? '—'}</span>
                      </div>
                      <div className="metric-item">
                        <span className="metric-label">内存</span>
                        <span className="metric-val mono">{c.memory_usage ?? '—'}</span>
                      </div>
                      <div className="metric-item">
                        <span className="metric-label">Init PID</span>
                        <span className="metric-val mono">{c.pid ?? '—'}</span>
                      </div>
                    </div>

                    {containerSessions.length > 0 && (
                      <div className="card-live-sessions">
                        {containerSessions.map((s) => (
                          <button
                            key={s.id}
                            type="button"
                            className="mini-session-btn"
                            onClick={() => onResumeSession(s.id)}
                          >
                            <Play size={11} />
                            继续 {s.user} 会话
                          </button>
                        ))}
                      </div>
                    )}

                    <div className="card-actions">
                      <button
                        type="button"
                        className="btn btn-primary card-enter-btn"
                        onClick={() => onOpenTerminal(c.name, 'root')}
                      >
                        <Terminal size={15} />
                        进入终端 (root)
                      </button>

                      <div className="user-dropdown-wrap">
                        <button
                          type="button"
                          className="btn btn-secondary"
                          onClick={() => toggleUserMenu(c.name)}
                          title="指定用户进入"
                        >
                          <User size={15} />
                          <ChevronDown size={14} />
                        </button>
                        {menuOpen && (
                          <div className="user-popover">
                            <div className="popover-title">选择登录用户</div>
                            {loadingUsers === c.name ? (
                              <div className="popover-loading">探测用户中...</div>
                            ) : (
                              users.map((u) => (
                                <button
                                  key={u}
                                  type="button"
                                  className="popover-item"
                                  onClick={() => {
                                    setUserMenuTarget(null);
                                    onOpenTerminal(c.name, u);
                                  }}
                                >
                                  <User size={13} />
                                  <span>{u}</span>
                                </button>
                              ))
                            )}
                          </div>
                        )}
                      </div>

                      <button
                        type="button"
                        className="btn btn-secondary"
                        onClick={() => onOpenFiles(c.name)}
                        title="浏览/上传/下载容器文件"
                      >
                        <FolderOpen size={15} />
                        <span>文件</span>
                      </button>
                    </div>
                  </article>
                );
              })}
            </div>
          )}
        </section>
      </main>
    </div>
  );
};
