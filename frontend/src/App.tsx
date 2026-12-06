import React, { useCallback, useEffect, useState } from 'react';
import {
  api,
  ApiError,
  NetworkStatus,
  SessionInfo,
  ShowResponse,
  Snippet,
} from './api/client';
import { LoginGate } from './components/LoginGate';
import { ContainerList } from './components/ContainerList';
import { TerminalWorkspace } from './components/TerminalWorkspace';
import { FileBrowser } from './components/FileBrowser';
import { NetworkSheet } from './components/NetworkSheet';

export const App: React.FC = () => {
  const [authChecked, setAuthChecked] = useState(false);
  const [authenticated, setAuthenticated] = useState(false);
  const [mockMode, setMockMode] = useState(false);

  const [containersData, setContainersData] = useState<ShowResponse | null>(null);
  const [sessions, setSessions] = useState<SessionInfo[]>([]);
  const [snippets, setSnippets] = useState<Snippet[]>([]);
  const [network, setNetwork] = useState<NetworkStatus | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [activeSessionId, setActiveSessionId] = useState<string | null>(null);
  const [fileBrowserContainer, setFileBrowserContainer] = useState<string | null>(null);
  const [networkOpen, setNetworkOpen] = useState(false);

  const handleAuthError = useCallback((err: unknown) => {
    if (err instanceof ApiError && err.status === 401) {
      setAuthenticated(false);
      setActiveSessionId(null);
      return true;
    }
    return false;
  }, []);

  const refreshSessions = useCallback(async () => {
    try {
      const res = await api.listSessions();
      setSessions(res.sessions);
    } catch (err) {
      handleAuthError(err);
    }
  }, [handleAuthError]);

  const refreshSnippets = useCallback(async () => {
    try {
      const res = await api.listSnippets();
      setSnippets(res.snippets);
    } catch (err) {
      handleAuthError(err);
    }
  }, [handleAuthError]);

  const refreshAll = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const [cRes, sRes, snRes, nRes] = await Promise.all([
        api.listContainers(),
        api.listSessions(),
        api.listSnippets(),
        api.networkStatus(),
      ]);
      setContainersData(cRes);
      setSessions(sRes.sessions);
      setSnippets(snRes.snippets);
      setNetwork(nRes);
    } catch (err) {
      if (!handleAuthError(err)) {
        setError(err instanceof Error ? err.message : '加载容器状态失败');
      }
    } finally {
      setLoading(false);
    }
  }, [handleAuthError]);

  // Initial auth check + support QR one-time pairing URL (?pair=123456)
  useEffect(() => {
    const boot = async () => {
      try {
        const params = new URLSearchParams(window.location.search);
        const pairCode = params.get('pair');
        if (pairCode) {
          try {
            await api.login({ pairing_code: pairCode });
          } catch {
            // Fall through to status check
          }
          params.delete('pair');
          const clean = params.toString();
          const nextUrl = `${window.location.pathname}${clean ? `?${clean}` : ''}${window.location.hash}`;
          window.history.replaceState({}, '', nextUrl);
        }

        const status = await api.authStatus();
        setAuthenticated(status.authenticated);
        setMockMode(status.mock_mode);
      } catch {
        setAuthenticated(false);
      } finally {
        setAuthChecked(true);
      }
    };
    void boot();
  }, []);

  useEffect(() => {
    if (authenticated) {
      void refreshAll();
    }
  }, [authenticated, refreshAll]);

  // Periodic background container & session refresh on home view
  useEffect(() => {
    if (!authenticated || activeSessionId) return;
    const timer = window.setInterval(() => {
      void refreshAll();
    }, 8000);
    return () => window.clearInterval(timer);
  }, [authenticated, activeSessionId, refreshAll]);

  const handleOpenTerminal = async (container: string, user = 'root') => {
    setError(null);
    try {
      const created = await api.createSession({ container, user });
      setSessions((prev) => [...prev, created]);
      setActiveSessionId(created.id);
    } catch (err) {
      if (!handleAuthError(err)) {
        setError(err instanceof Error ? err.message : '启动终端失败');
      }
    }
  };

  const handleCloseSession = async (id: string) => {
    try {
      await api.closeSession(id);
    } catch {
      // ignore if already gone
    }
    setSessions((prev) => {
      const remaining = prev.filter((s) => s.id !== id);
      if (activeSessionId === id) {
        setActiveSessionId(remaining.length > 0 ? remaining[remaining.length - 1].id : null);
      }
      return remaining;
    });
  };

  const handleLogout = async () => {
    try {
      await api.logout();
    } finally {
      setAuthenticated(false);
      setActiveSessionId(null);
    }
  };

  if (!authChecked) {
    return (
      <div className="boot-screen">
        <div className="spinner" />
        <span>正在连接 Droidspaces Console...</span>
      </div>
    );
  }

  if (!authenticated) {
    return <LoginGate mockMode={mockMode} onAuthenticated={() => setAuthenticated(true)} />;
  }

  return (
    <>
      {activeSessionId && sessions.length > 0 ? (
        <TerminalWorkspace
          sessions={sessions}
          activeSessionId={activeSessionId}
          containers={containersData?.running ?? []}
          snippets={snippets}
          onSelectSession={setActiveSessionId}
          onCreateSession={handleOpenTerminal}
          onCloseSession={handleCloseSession}
          onBackHome={() => {
            setActiveSessionId(null);
            void refreshAll();
          }}
          onOpenFiles={(c) => setFileBrowserContainer(c)}
          onOpenNetwork={() => setNetworkOpen(true)}
          onRefreshSnippets={refreshSnippets}
          onRefreshSessions={refreshSessions}
        />
      ) : (
        <ContainerList
          containersData={containersData}
          sessions={sessions}
          network={network}
          loading={loading}
          error={error}
          onRefresh={() => void refreshAll()}
          onOpenTerminal={handleOpenTerminal}
          onResumeSession={setActiveSessionId}
          onCloseSession={handleCloseSession}
          onOpenFiles={(c) => setFileBrowserContainer(c)}
          onOpenNetwork={() => setNetworkOpen(true)}
        />
      )}

      <FileBrowser
        container={fileBrowserContainer}
        onClose={() => setFileBrowserContainer(null)}
      />

      <NetworkSheet
        open={networkOpen}
        network={network}
        onClose={() => setNetworkOpen(false)}
        onUpdated={setNetwork}
        onLogout={handleLogout}
      />
    </>
  );
};
