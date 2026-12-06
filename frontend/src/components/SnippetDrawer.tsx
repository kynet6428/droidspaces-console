import React, { useMemo, useState } from 'react';
import { Pencil, Play, Plus, Search, Send, Trash2, X } from 'lucide-react';
import { api, Snippet, SnippetInput } from '../api/client';

interface SnippetDrawerProps {
  open: boolean;
  snippets: Snippet[];
  onClose: () => void;
  onRefresh: () => void;
  onExecute: (command: string, autoEnter: boolean) => void;
}

const EMPTY_FORM: SnippetInput = {
  name: '',
  command: '',
  category: 'General',
  auto_enter: true,
};

export const SnippetDrawer: React.FC<SnippetDrawerProps> = ({
  open,
  snippets,
  onClose,
  onRefresh,
  onExecute,
}) => {
  const [query, setQuery] = useState('');
  const [editingId, setEditingId] = useState<string | null>(null);
  const [showForm, setShowForm] = useState(false);
  const [form, setForm] = useState<SnippetInput>(EMPTY_FORM);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return snippets;
    return snippets.filter(
      (s) =>
        s.name.toLowerCase().includes(q) ||
        s.command.toLowerCase().includes(q) ||
        s.category.toLowerCase().includes(q),
    );
  }, [snippets, query]);

  if (!open) return null;

  const openCreate = () => {
    setEditingId(null);
    setForm(EMPTY_FORM);
    setError(null);
    setShowForm(true);
  };

  const openEdit = (item: Snippet) => {
    setEditingId(item.id);
    setForm({
      name: item.name,
      command: item.command,
      category: item.category,
      auto_enter: item.auto_enter,
    });
    setError(null);
    setShowForm(true);
  };

  const handleSave = async (e: React.FormEvent) => {
    e.preventDefault();
    setSaving(true);
    setError(null);
    try {
      if (editingId) {
        await api.updateSnippet(editingId, form);
      } else {
        await api.createSnippet(form);
      }
      setShowForm(false);
      onRefresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : '保存失败');
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async (id: string) => {
    try {
      await api.deleteSnippet(id);
      onRefresh();
    } catch {
      // ignore
    }
  };

  return (
    <div className="drawer-backdrop" onClick={onClose}>
      <aside className="drawer-panel" onClick={(e) => e.stopPropagation()}>
        <div className="drawer-header">
          <h3>快捷命令片段</h3>
          <div className="drawer-header-actions">
            <button type="button" className="btn btn-sm btn-primary" onClick={openCreate}>
              <Plus size={14} />
              新增
            </button>
            <button type="button" className="btn btn-icon" onClick={onClose}>
              <X size={16} />
            </button>
          </div>
        </div>

        {showForm ? (
          <form onSubmit={handleSave} className="snippet-form">
            <label className="field">
              <span>名称</span>
              <input
                type="text"
                value={form.name}
                onChange={(e) => setForm({ ...form, name: e.target.value })}
                placeholder="例如：查看 Nginx 日志"
                required
              />
            </label>
            <label className="field">
              <span>命令内容</span>
              <textarea
                rows={3}
                className="mono"
                value={form.command}
                onChange={(e) => setForm({ ...form, command: e.target.value })}
                placeholder="tail -n 100 -f /var/log/nginx/error.log"
                required
              />
            </label>
            <label className="field">
              <span>分类</span>
              <input
                type="text"
                value={form.category}
                onChange={(e) => setForm({ ...form, category: e.target.value })}
                placeholder="System / Network / Logs"
              />
            </label>
            <label className="checkbox-row">
              <input
                type="checkbox"
                checked={form.auto_enter}
                onChange={(e) => setForm({ ...form, auto_enter: e.target.checked })}
              />
              <span>发送后自动回车执行</span>
            </label>
            {error && <div className="error-banner">{error}</div>}
            <div className="form-actions">
              <button
                type="button"
                className="btn btn-ghost"
                onClick={() => setShowForm(false)}
              >
                取消
              </button>
              <button type="submit" className="btn btn-primary" disabled={saving}>
                {saving ? '保存中...' : '保存片段'}
              </button>
            </div>
          </form>
        ) : (
          <>
            <div className="search-box">
              <Search size={14} />
              <input
                type="text"
                placeholder="搜索命令或分类..."
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
            </div>

            <div className="snippet-list">
              {filtered.map((s) => (
                <div key={s.id} className="snippet-item">
                  <div className="snippet-top">
                    <div>
                      <span className="snippet-name">{s.name}</span>
                      <span className="snippet-cat">{s.category}</span>
                    </div>
                    <div className="snippet-ops">
                      <button
                        type="button"
                        className="icon-tiny"
                        onClick={() => openEdit(s)}
                        title="编辑"
                      >
                        <Pencil size={13} />
                      </button>
                      <button
                        type="button"
                        className="icon-tiny danger"
                        onClick={() => handleDelete(s.id)}
                        title="删除"
                      >
                        <Trash2 size={13} />
                      </button>
                    </div>
                  </div>
                  <code className="snippet-cmd">{s.command}</code>
                  <div className="snippet-run-row">
                    <button
                      type="button"
                      className="btn btn-xs btn-primary"
                      onClick={() => {
                        onExecute(s.command, true);
                        onClose();
                      }}
                    >
                      <Play size={12} />
                      直接执行
                    </button>
                    <button
                      type="button"
                      className="btn btn-xs btn-secondary"
                      onClick={() => {
                        onExecute(s.command, false);
                        onClose();
                      }}
                    >
                      <Send size={12} />
                      仅填入
                    </button>
                  </div>
                </div>
              ))}
            </div>
          </>
        )}
      </aside>
    </div>
  );
};
