import React, { useState } from 'react';
import { KeyRound, Lock, ShieldCheck, Terminal } from 'lucide-react';
import { api, ApiError } from '../api/client';

interface LoginGateProps {
  mockMode: boolean;
  onAuthenticated: () => void;
}

export const LoginGate: React.FC<LoginGateProps> = ({ mockMode, onAuthenticated }) => {
  const [mode, setMode] = useState<'password' | 'pairing'>('password');
  const [password, setPassword] = useState('');
  const [pairingCode, setPairingCode] = useState('');
  const [remember, setRemember] = useState(true);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setSubmitting(true);
    try {
      if (mode === 'password') {
        await api.login({ password, remember });
      } else {
        await api.login({ pairing_code: pairingCode.trim(), remember });
      }
      onAuthenticated();
    } catch (err) {
      if (err instanceof ApiError) {
        setError(err.message);
      } else {
        setError('连接失败，请确认手机端 ds-console 正在运行');
      }
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="login-page">
      <div className="login-card">
        <div className="login-brand">
          <div className="brand-badge">
            <Terminal size={24} />
          </div>
          <div>
            <h1>Droidspaces Console</h1>
            <p>跨设备容器调试终端{mockMode ? ' · MOCK' : ''}</p>
          </div>
        </div>

        <div className="segmented-tabs">
          <button
            type="button"
            className={mode === 'password' ? 'active' : ''}
            onClick={() => {
              setMode('password');
              setError(null);
            }}
          >
            <Lock size={15} />
            密码验证
          </button>
          <button
            type="button"
            className={mode === 'pairing' ? 'active' : ''}
            onClick={() => {
              setMode('pairing');
              setError(null);
            }}
          >
            <KeyRound size={15} />
            6 位配对码
          </button>
        </div>

        <form onSubmit={handleSubmit} className="login-form">
          {mode === 'password' ? (
            <label className="field">
              <span>访问密码</span>
              <input
                type="password"
                autoFocus
                autoComplete="current-password"
                placeholder="输入控制台访问密码"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                required
              />
            </label>
          ) : (
            <label className="field">
              <span>一次性 6 位配对码</span>
              <input
                type="text"
                inputMode="numeric"
                pattern="[0-9]{6}"
                maxLength={6}
                autoFocus
                placeholder="例如 482910"
                className="pairing-input"
                value={pairingCode}
                onChange={(e) => setPairingCode(e.target.value.replace(/\D/g, '').slice(0, 6))}
                required
              />
            </label>
          )}

          <label className="checkbox-row">
            <input
              type="checkbox"
              checked={remember}
              onChange={(e) => setRemember(e.target.checked)}
            />
            <span>记住此浏览器（365 天免重复输密码）</span>
          </label>

          {error && <div className="error-banner">{error}</div>}

          <button type="submit" className="btn btn-primary btn-full" disabled={submitting}>
            <ShieldCheck size={16} />
            {submitting ? '正在验证...' : '验证并进入控制台'}
          </button>
        </form>

        <p className="login-hint">
          默认仅允许局域网设备访问（公网 IP 已拦截）。勾选「记住此浏览器」后下次打开无需重新输密码；随时可在手机 App 设置中一键下线所有已记住浏览器。
        </p>
      </div>
    </div>
  );
};
