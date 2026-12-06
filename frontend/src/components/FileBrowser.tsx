import React, { useCallback, useEffect, useRef, useState } from 'react';
import {
  ArrowUp,
  Download,
  FileText,
  Folder,
  Link2,
  RefreshCw,
  Upload,
  X,
} from 'lucide-react';
import { api, FileEntry } from '../api/client';

interface FileBrowserProps {
  container: string | null;
  onClose: () => void;
}

const QUICK_PATHS = ['/root', '/tmp', '/etc', '/var/log', '/'];

function formatBytes(size: number): string {
  if (size < 1024) return `${size} B`;
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`;
  if (size < 1024 * 1024 * 1024) return `${(size / (1024 * 1024)).toFixed(1)} MB`;
  return `${(size / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export const FileBrowser: React.FC<FileBrowserProps> = ({ container, onClose }) => {
  const [path, setPath] = useState('/root');
  const [pathInput, setPathInput] = useState('/root');
  const [entries, setEntries] = useState<FileEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);

  const loadDir = useCallback(
    async (targetPath: string) => {
      if (!container) return;
      setLoading(true);
      setError(null);
      try {
        const res = await api.listFiles(container, targetPath);
        setPath(res.path);
        setPathInput(res.path);
        setEntries(res.entries);
      } catch (err) {
        setError(err instanceof Error ? err.message : '读取目录失败');
      } finally {
        setLoading(false);
      }
    },
    [container],
  );

  useEffect(() => {
    if (container) {
      loadDir('/root');
    }
  }, [container, loadDir]);

  if (!container) return null;

  const parentPath = () => {
    if (path === '/') return '/';
    const parts = path.split('/').filter(Boolean);
    parts.pop();
    return parts.length === 0 ? '/' : `/${parts.join('/')}`;
  };

  const handleUpload = async (files: FileList | File[]) => {
    if (!files.length) return;
    setUploading(true);
    setError(null);
    setNotice(null);
    try {
      const res = await api.uploadFiles(container, path, files);
      setNotice(`已上传 ${res.uploaded.length} 个文件到 ${path}`);
      await loadDir(path);
    } catch (err) {
      setError(err instanceof Error ? err.message : '上传失败');
    } finally {
      setUploading(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div
        className={`modal-card modal-lg ${dragging ? 'drop-active' : ''}`}
        onClick={(e) => e.stopPropagation()}
        onDragOver={(e) => {
          e.preventDefault();
          setDragging(true);
        }}
        onDragLeave={() => setDragging(false)}
        onDrop={(e) => {
          e.preventDefault();
          setDragging(false);
          if (e.dataTransfer.files?.length) {
            void handleUpload(e.dataTransfer.files);
          }
        }}
      >
        <div className="modal-header">
          <div>
            <h3>文件管理 · {container}</h3>
            <p className="modal-sub">支持点击或拖拽电脑文件到此窗口直接上传进容器</p>
          </div>
          <button type="button" className="btn btn-icon" onClick={onClose}>
            <X size={17} />
          </button>
        </div>

        <form
          className="path-bar"
          onSubmit={(e) => {
            e.preventDefault();
            void loadDir(pathInput);
          }}
        >
          <button
            type="button"
            className="btn btn-icon"
            onClick={() => void loadDir(parentPath())}
            disabled={path === '/' || loading}
            title="返回上级目录"
          >
            <ArrowUp size={15} />
          </button>
          <input
            type="text"
            className="mono path-input"
            value={pathInput}
            onChange={(e) => setPathInput(e.target.value)}
          />
          <button type="submit" className="btn btn-sm btn-secondary">
            前往
          </button>
          <button
            type="button"
            className="btn btn-icon"
            onClick={() => void loadDir(path)}
            disabled={loading}
            title="刷新目录"
          >
            <RefreshCw size={15} className={loading ? 'spin' : ''} />
          </button>
          <button
            type="button"
            className="btn btn-sm btn-primary"
            disabled={uploading}
            onClick={() => fileInputRef.current?.click()}
          >
            <Upload size={14} />
            <span>{uploading ? '上传中...' : '上传'}</span>
          </button>
          <input
            ref={fileInputRef}
            type="file"
            multiple
            hidden
            onChange={(e) => {
              if (e.target.files?.length) {
                void handleUpload(e.target.files);
                e.target.value = '';
              }
            }}
          />
        </form>

        <div className="quick-paths">
          {QUICK_PATHS.map((qp) => (
            <button
              key={qp}
              type="button"
              className={`chip-btn ${path === qp ? 'active' : ''}`}
              onClick={() => void loadDir(qp)}
            >
              {qp}
            </button>
          ))}
        </div>

        {notice && <div className="info-banner">{notice}</div>}
        {error && <div className="error-banner">{error}</div>}

        <div className="file-list">
          {entries.length === 0 && !loading ? (
            <div className="empty-inline">此目录为空</div>
          ) : (
            entries.map((entry) => (
              <div key={entry.path} className="file-row">
                <button
                  type="button"
                  className="file-row-main"
                  onClick={() => {
                    if (entry.kind === 'dir') {
                      void loadDir(entry.path);
                    }
                  }}
                >
                  {entry.kind === 'dir' ? (
                    <Folder size={16} className="text-accent" />
                  ) : entry.kind === 'link' ? (
                    <Link2 size={16} className="text-warn" />
                  ) : (
                    <FileText size={16} className="text-muted" />
                  )}
                  <span className="file-name mono">{entry.name}</span>
                </button>
                <span className="file-perms mono">{entry.permissions}</span>
                <span className="file-size mono">
                  {entry.kind === 'dir' ? '目录' : formatBytes(entry.size)}
                </span>
                {entry.kind !== 'dir' ? (
                  <a
                    className="btn btn-xs btn-secondary"
                    href={api.downloadFileUrl(container, entry.path)}
                    download={entry.name}
                  >
                    <Download size={13} />
                    <span>下载</span>
                  </a>
                ) : (
                  <span className="file-action-spacer" />
                )}
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
};
