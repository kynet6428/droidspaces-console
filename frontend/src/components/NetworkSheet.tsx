import React, { useEffect, useState } from 'react';
import QRCode from 'qrcode';
import {
  Check,
  Copy,
  Globe,
  KeyRound,
  Lock,
  LogOut,
  QrCode,
  Shield,
  ShieldAlert,
  Usb,
  Wifi,
  WifiOff,
  X,
} from 'lucide-react';
import { api, NetworkStatus, PairingCodeInfo } from '../api/client';

interface NetworkSheetProps {
  open: boolean;
  network: NetworkStatus | null;
  onClose: () => void;
  onUpdated: (next: NetworkStatus) => void;
  onLogout: () => void;
}

export const NetworkSheet: React.FC<NetworkSheetProps> = ({
  open,
  network,
  onClose,
  onUpdated,
  onLogout,
}) => {
  const [toggling, setToggling] = useState(false);
  const [togglingPublic, setTogglingPublic] = useState(false);
  const [revoking, setRevoking] = useState(false);
  const [pairing, setPairing] = useState<PairingCodeInfo | null>(null);
  const [qrDataUrl, setQrDataUrl] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [currentPwd, setCurrentPwd] = useState('');
  const [newPwd, setNewPwd] = useState('');
  const [pwdSaving, setPwdSaving] = useState(false);
  const [pwdMsg, setPwdMsg] = useState<{ kind: 'ok' | 'err'; text: string } | null>(null);
  const [showAdb, setShowAdb] = useState(false);

  const primaryUrl = network?.lan_interfaces[0]?.url ?? network?.local_url ?? '';

  useEffect(() => {
    if (!pairing || !primaryUrl) {
      setQrDataUrl(null);
      return;
    }
    const pairUrl = `${primaryUrl}/?pair=${pairing.code}`;
    QRCode.toDataURL(pairUrl, {
      width: 176,
      margin: 1,
      color: { dark: '#0b101b', light: '#ffffff' },
    })
      .then(setQrDataUrl)
      .catch(() => setQrDataUrl(null));
  }, [pairing, primaryUrl]);

  if (!open || !network) return null;

  const copyText = async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      setTimeout(() => setCopiedKey(null), 1800);
    } catch {
      // ignore
    }
  };

  const handleToggleLan = async () => {
    setToggling(true);
    try {
      const next = await api.toggleLan(!network.lan_enabled);
      onUpdated(next);
    } finally {
      setToggling(false);
    }
  };

  const handleTogglePublic = async () => {
    setTogglingPublic(true);
    try {
      const next = await api.togglePublicAccess(!network.allow_public_access);
      onUpdated(next);
    } finally {
      setTogglingPublic(false);
    }
  };

  const handleRevokeAll = async () => {
    setRevoking(true);
    setPwdMsg(null);
    try {
      await api.revokeAllSessions();
      setPwdMsg({ kind: 'ok', text: '已踢出所有其他已记住的浏览器，它们下次访问需重新验证。' });
    } catch (err) {
      setPwdMsg({
        kind: 'err',
        text: err instanceof Error ? err.message : '操作失败',
      });
    } finally {
      setRevoking(false);
    }
  };

  const handleGeneratePairing = async () => {
    const info = await api.createPairingCode();
    setPairing(info);
  };

  const handleChangePassword = async (e: React.FormEvent) => {
    e.preventDefault();
    setPwdMsg(null);
    setPwdSaving(true);
    try {
      await api.changePassword(newPwd, network.is_local_client ? undefined : currentPwd);
      setCurrentPwd('');
      setNewPwd('');
      const refreshed = await api.networkStatus();
      onUpdated(refreshed);
      setPwdMsg({ kind: 'ok', text: '访问密码已更新！电脑访问手机 IP 时请使用新密码登录。' });
    } catch (err) {
      setPwdMsg({
        kind: 'err',
        text: err instanceof Error ? err.message : '修改密码失败',
      });
    } finally {
      setPwdSaving(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <div>
            <h3>网页连接与密码设置</h3>
            <p className="modal-sub">管理电脑直连地址、登录密码与一次性配对码</p>
          </div>
          <button type="button" className="btn btn-icon" onClick={onClose}>
            <X size={17} />
          </button>
        </div>

        {/* Password Management — placed near top so it's immediately visible */}
        <div className="setting-box">
          <div className="setting-title">
            <Shield size={18} className="text-accent" />
            <div>
              <strong>电脑登录密码</strong>
              <div className="setting-desc">
                {network.is_local_client
                  ? '你在手机本机打开，可直接输入新密码完成设置（无需填写旧密码）。'
                  : '修改访问密码前需验证当前密码。'}
              </div>
            </div>
          </div>

          {network.initial_password && (
            <div className="lan-item">
              <div>
                <span className="setting-desc" style={{ marginTop: 0 }}>当前随机初始密码：</span>
                <code className="lan-url">{network.initial_password}</code>
              </div>
              <button
                type="button"
                className="btn btn-xs btn-secondary"
                onClick={() => copyText('initpwd', network.initial_password!)}
              >
                {copiedKey === 'initpwd' ? <Check size={13} /> : <Copy size={13} />}
                <span>{copiedKey === 'initpwd' ? '已复制' : '复制'}</span>
              </button>
            </div>
          )}

          <form onSubmit={handleChangePassword} className="pwd-form">
            {!network.is_local_client && (
              <input
                type="password"
                placeholder="当前密码"
                value={currentPwd}
                onChange={(e) => setCurrentPwd(e.target.value)}
                required
              />
            )}
            <input
              type="password"
              placeholder="输入新密码（至少 4 位）"
              minLength={4}
              value={newPwd}
              onChange={(e) => setNewPwd(e.target.value)}
              required
            />
            <button type="submit" className="btn btn-sm btn-primary" disabled={pwdSaving}>
              <Lock size={14} />
              <span>{pwdSaving ? '保存中...' : '保存新密码'}</span>
            </button>
          </form>
          {pwdMsg && (
            <div className={pwdMsg.kind === 'ok' ? 'info-banner' : 'error-banner'}>
              {pwdMsg.text}
            </div>
          )}
          <div className="setting-row" style={{ paddingTop: 4 }}>
            <span className="setting-desc" style={{ marginTop: 0 }}>
              电脑登录时勾选「记住此浏览器」可 365 天免重复输密码
            </span>
            <button
              type="button"
              className="btn btn-xs btn-danger-outline"
              disabled={revoking}
              onClick={handleRevokeAll}
            >
              <ShieldAlert size={13} />
              <span>{revoking ? '处理中...' : '下线其他已记住浏览器'}</span>
            </button>
          </div>
        </div>

        {/* LAN Toggle & Phone IP Card */}
        <div className="setting-box">
          <div className="setting-row">
            <div className="setting-title">
              {network.lan_enabled ? (
                <Wifi size={18} className="text-accent" />
              ) : (
                <WifiOff size={18} className="text-muted" />
              )}
              <div>
                <strong>局域网直连（仅私有网段）</strong>
                <div className="setting-desc">
                  {network.lan_enabled
                    ? '已开启：仅允许本机及局域网段（192.168 / 10 / 172.16-31）访问，公网 IP 默认拦截'
                    : '已关闭：仅手机本机 127.0.0.1 可访问'}
                </div>
              </div>
            </div>
            <button
              type="button"
              className={`btn btn-sm ${network.lan_enabled ? 'btn-danger-outline' : 'btn-primary'}`}
              disabled={toggling}
              onClick={handleToggleLan}
            >
              {toggling ? '切换中...' : network.lan_enabled ? '关闭局域网' : '开启局域网'}
            </button>
          </div>

          <div
            className="setting-row"
            style={{ paddingTop: 8, borderTop: '1px solid rgba(148,163,184,0.12)' }}
          >
            <div className="setting-title">
              <Globe
                size={18}
                className={network.allow_public_access ? 'text-warn' : 'text-muted'}
              />
              <div>
                <strong>允许公网访问（默认关闭）</strong>
                <div className="setting-desc">
                  {network.allow_public_access
                    ? '已开启：允许非局域网公网 IP 访问（请务必设置强密码！）'
                    : '已关闭（推荐）：强制拦截所有公网 IPv4 / IPv6 请求，仅限局域网'}
                </div>
              </div>
            </div>
            <button
              type="button"
              className={`btn btn-sm ${network.allow_public_access ? 'btn-danger-outline' : 'btn-secondary'}`}
              disabled={togglingPublic}
              onClick={handleTogglePublic}
            >
              {togglingPublic
                ? '切换中...'
                : network.allow_public_access
                  ? '关闭公网'
                  : '开启公网'}
            </button>
          </div>

          {network.lan_enabled && (
            <div className="lan-list">
              {network.lan_interfaces.length === 0 ? (
                <div className="empty-inline">
                  未探测到局域网 IP，请确认手机已连接 Wi-Fi 或开启热点（端口 {network.port}）。
                </div>
              ) : (
                network.lan_interfaces.map((iface) => (
                  <div key={iface.ip} className="lan-item">
                    <div>
                      <code className="lan-url">{iface.url}</code>
                      <span className="iface-chip">{iface.interface}</span>
                    </div>
                    <button
                      type="button"
                      className="btn btn-xs btn-secondary"
                      onClick={() => copyText(iface.ip, iface.url)}
                    >
                      {copiedKey === iface.ip ? <Check size={13} /> : <Copy size={13} />}
                      <span>{copiedKey === iface.ip ? '已复制' : '复制'}</span>
                    </button>
                  </div>
                ))
              )}
            </div>
          )}
        </div>

        {/* One-time Pairing Code & QR */}
        <div className="setting-box">
          <div className="setting-row">
            <div className="setting-title">
              <QrCode size={18} className="text-accent" />
              <div>
                <strong>一次性快速配对码</strong>
                <div className="setting-desc">60 秒有效且单次作废，免输密码快速授权电脑</div>
              </div>
            </div>
            <button
              type="button"
              className="btn btn-sm btn-secondary"
              onClick={handleGeneratePairing}
            >
              <KeyRound size={14} />
              <span>{pairing ? '重新生成' : '生成配对码'}</span>
            </button>
          </div>

          {pairing && (
            <div className="pairing-result">
              <div className="pairing-code-display mono">{pairing.code}</div>
              {qrDataUrl && <img src={qrDataUrl} alt="配对二维码" className="qr-img" />}
              <p className="setting-desc">
                电脑打开手机 IP 后切换到「6 位配对码」输入即可，或使用另一台设备扫码直连。
              </p>
            </div>
          )}
        </div>

        {/* Optional ADB Fallback & Logout */}
        <div className="setting-box subtle">
          <button
            type="button"
            className="collapse-trigger"
            onClick={() => setShowAdb((v) => !v)}
          >
            <Usb size={15} />
            <span>备选：未连同一 Wi-Fi 时通过 USB / ADB 转发访问</span>
          </button>
          {showAdb && (
            <div className="adb-box">
              <code className="mono">{network.adb_forward_cmd}</code>
              <button
                type="button"
                className="btn btn-xs btn-secondary"
                onClick={() => copyText('adb', network.adb_forward_cmd)}
              >
                {copiedKey === 'adb' ? <Check size={13} /> : <Copy size={13} />}
                <span>{copiedKey === 'adb' ? '已复制' : '复制'}</span>
              </button>
            </div>
          )}
        </div>

        {!network.is_local_client && (
          <button
            type="button"
            className="btn btn-sm btn-danger-outline"
            onClick={() => {
              onClose();
              onLogout();
            }}
          >
            <LogOut size={14} />
            <span>退出当前浏览器登录</span>
          </button>
        )}
      </div>
    </div>
  );
};
