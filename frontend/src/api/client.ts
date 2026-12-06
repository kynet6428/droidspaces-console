export interface AuthStatus {
  authenticated: boolean;
  lan_enabled: boolean;
  mock_mode: boolean;
}

export interface ContainerInfo {
  name: string;
  status: string;
  distribution: string | null;
  hostname: string | null;
  ip: string | null;
  pid: number | null;
  uptime: string | null;
  cpu_usage: string | null;
  memory_usage: string | null;
}

export interface ShowResponse {
  total: number;
  ram_total_kb: number | null;
  running: ContainerInfo[];
  mock_mode: boolean;
}

export interface SessionInfo {
  id: string;
  container: string;
  user: string;
  created_at: number;
  running: boolean;
  exit_code: number | null;
  cols: number;
  rows: number;
}

export interface Snippet {
  id: string;
  name: string;
  command: string;
  category: string;
  auto_enter: boolean;
}

export interface SnippetInput {
  name: string;
  command: string;
  category: string;
  auto_enter: boolean;
}

export interface FileEntry {
  name: string;
  path: string;
  kind: 'dir' | 'file' | 'link' | 'other' | string;
  size: number;
  modified: number;
  permissions: string;
}

export interface DirectoryListing {
  container: string;
  path: string;
  entries: FileEntry[];
}

export interface LanInterface {
  interface: string;
  ip: string;
  url: string;
}

export interface NetworkStatus {
  port: number;
  lan_enabled: boolean;
  allow_public_access: boolean;
  local_url: string;
  lan_interfaces: LanInterface[];
  adb_forward_cmd: string;
  is_local_client: boolean;
  initial_password: string | null;
  has_custom_password: boolean;
}

export interface PairingCodeInfo {
  code: string;
  expires_in_secs: number;
}

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

const TOKEN_STORAGE_KEY = 'ds_console_saved_token';

export function getSavedToken(): string | null {
  try {
    return window.localStorage.getItem(TOKEN_STORAGE_KEY);
  } catch {
    return null;
  }
}

export function setSavedToken(token: string | null): void {
  try {
    if (token) {
      window.localStorage.setItem(TOKEN_STORAGE_KEY, token);
    } else {
      window.localStorage.removeItem(TOKEN_STORAGE_KEY);
    }
  } catch {
    // ignore storage errors
  }
}

async function requestJson<T>(url: string, init?: RequestInit): Promise<T> {
  const savedToken = getSavedToken();
  const res = await fetch(url, {
    credentials: 'same-origin',
    ...init,
    headers: {
      ...(savedToken ? { Authorization: `Bearer ${savedToken}` } : {}),
      ...(init?.body && !(init.body instanceof FormData)
        ? { 'Content-Type': 'application/json' }
        : {}),
      ...(init?.headers ?? {}),
    },
  });
  const text = await res.text();
  let parsed: Record<string, unknown> | null = null;
  try {
    parsed = text ? (JSON.parse(text) as Record<string, unknown>) : null;
  } catch {
    parsed = null;
  }
  if (!res.ok) {
    if (res.status === 401) {
      setSavedToken(null);
    }
    const msg =
      (parsed && typeof parsed.error === 'string' && parsed.error) ||
      text ||
      `HTTP ${res.status}`;
    throw new ApiError(res.status, msg);
  }
  return (parsed ?? {}) as T;
}

export const api = {
  authStatus: () => requestJson<AuthStatus>('/api/auth/status'),
  login: async (payload: { password?: string; pairing_code?: string; remember?: boolean }) => {
    const res = await requestJson<{ authenticated: boolean; remember: boolean; token: string }>(
      '/api/auth/login',
      {
        method: 'POST',
        body: JSON.stringify(payload),
      },
    );
    if (payload.remember !== false && res.token) {
      setSavedToken(res.token);
    } else {
      setSavedToken(null);
    }
    return res;
  },
  logout: async () => {
    setSavedToken(null);
    return requestJson<{ ok: boolean }>('/api/auth/logout', { method: 'POST' });
  },
  changePassword: async (new_password: string, current_password?: string) => {
    const res = await requestJson<{ ok: boolean; token?: string }>('/api/auth/password', {
      method: 'POST',
      body: JSON.stringify(
        current_password ? { current_password, new_password } : { new_password },
      ),
    });
    if (res.token && getSavedToken()) {
      setSavedToken(res.token);
    }
    return res;
  },
  revokeAllSessions: async () => {
    const res = await requestJson<{ ok: boolean; token?: string }>('/api/auth/revoke-all', {
      method: 'POST',
    });
    if (res.token && getSavedToken()) {
      setSavedToken(res.token);
    }
    return res;
  },
  createPairingCode: () =>
    requestJson<PairingCodeInfo>('/api/auth/pairing-code', { method: 'POST' }),

  listContainers: () => requestJson<ShowResponse>('/api/containers'),
  listContainerUsers: (container: string) =>
    requestJson<{ users: string[] }>(
      `/api/containers/${encodeURIComponent(container)}/users`,
    ),

  listSessions: () => requestJson<{ sessions: SessionInfo[] }>('/api/sessions'),
  createSession: (payload: {
    container: string;
    user?: string;
    cols?: number;
    rows?: number;
  }) =>
    requestJson<SessionInfo>('/api/sessions', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  closeSession: (id: string) =>
    requestJson<{ ok: boolean }>(`/api/sessions/${encodeURIComponent(id)}`, {
      method: 'DELETE',
    }),

  listSnippets: () => requestJson<{ snippets: Snippet[] }>('/api/snippets'),
  createSnippet: (input: SnippetInput) =>
    requestJson<Snippet>('/api/snippets', {
      method: 'POST',
      body: JSON.stringify(input),
    }),
  updateSnippet: (id: string, input: SnippetInput) =>
    requestJson<Snippet>(`/api/snippets/${encodeURIComponent(id)}`, {
      method: 'PUT',
      body: JSON.stringify(input),
    }),
  deleteSnippet: (id: string) =>
    requestJson<{ ok: boolean }>(`/api/snippets/${encodeURIComponent(id)}`, {
      method: 'DELETE',
    }),

  listFiles: (container: string, path: string) =>
    requestJson<DirectoryListing>(
      `/api/containers/${encodeURIComponent(container)}/files?path=${encodeURIComponent(path)}`,
    ),
  downloadFileUrl: (container: string, path: string) => {
    const savedToken = getSavedToken();
    const tokenPart = savedToken ? `&token=${encodeURIComponent(savedToken)}` : '';
    return `/api/containers/${encodeURIComponent(container)}/files/download?path=${encodeURIComponent(path)}${tokenPart}`;
  },
  uploadFiles: (container: string, dirPath: string, files: FileList | File[]) => {
    const form = new FormData();
    Array.from(files).forEach((f) => form.append('file', f, f.name));
    return requestJson<{ uploaded: string[] }>(
      `/api/containers/${encodeURIComponent(container)}/files/upload?path=${encodeURIComponent(dirPath)}`,
      {
        method: 'POST',
        body: form,
      },
    );
  },

  networkStatus: () => requestJson<NetworkStatus>('/api/network/status'),
  toggleLan: (enabled: boolean) =>
    requestJson<NetworkStatus>('/api/network/lan', {
      method: 'POST',
      body: JSON.stringify({ enabled }),
    }),
  togglePublicAccess: (enabled: boolean) =>
    requestJson<NetworkStatus>('/api/network/public', {
      method: 'POST',
      body: JSON.stringify({ enabled }),
    }),
};

export function terminalWsUrl(sessionId: string): string {
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  const savedToken = getSavedToken();
  const query = savedToken ? `?token=${encodeURIComponent(savedToken)}` : '';
  return `${proto}//${window.location.host}/ws/terminal/${encodeURIComponent(sessionId)}${query}`;
}
