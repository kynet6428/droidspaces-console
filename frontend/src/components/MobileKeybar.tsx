import React from 'react';
import { BookMarked, ClipboardPaste } from 'lucide-react';

interface MobileKeybarProps {
  ctrlSticky: boolean;
  altSticky: boolean;
  onToggleCtrl: () => void;
  onToggleAlt: () => void;
  onSendRaw: (seq: string) => void;
  onPaste: () => void;
  onOpenSnippets: () => void;
}

export const MobileKeybar: React.FC<MobileKeybarProps> = ({
  ctrlSticky,
  altSticky,
  onToggleCtrl,
  onToggleAlt,
  onSendRaw,
  onPaste,
  onOpenSnippets,
}) => {
  const sendKey = (seq: string) => {
    onSendRaw(seq);
  };

  return (
    <div className="mobile-keybar" role="toolbar" aria-label="终端快捷键栏">
      <button type="button" className="key-btn" onClick={() => sendKey('\x1b')}>
        ESC
      </button>
      <button type="button" className="key-btn" onClick={() => sendKey('\t')}>
        TAB
      </button>
      <button
        type="button"
        className={`key-btn ${ctrlSticky ? 'key-active' : ''}`}
        onClick={onToggleCtrl}
      >
        CTRL
      </button>
      <button
        type="button"
        className={`key-btn ${altSticky ? 'key-active' : ''}`}
        onClick={onToggleAlt}
      >
        ALT
      </button>
      <button type="button" className="key-btn key-danger" onClick={() => sendKey('\x03')}>
        ^C
      </button>
      <button type="button" className="key-btn" onClick={() => sendKey('\x04')}>
        ^D
      </button>
      <button type="button" className="key-btn" onClick={() => sendKey('\x0c')}>
        ^L
      </button>
      <button type="button" className="key-btn" onClick={() => sendKey('\x1b[A')}>
        ↑
      </button>
      <button type="button" className="key-btn" onClick={() => sendKey('\x1b[B')}>
        ↓
      </button>
      <button type="button" className="key-btn" onClick={() => sendKey('\x1b[D')}>
        ←
      </button>
      <button type="button" className="key-btn" onClick={() => sendKey('\x1b[C')}>
        →
      </button>
      <button type="button" className="key-btn" onClick={() => sendKey('|')}>
        |
      </button>
      <button type="button" className="key-btn" onClick={() => sendKey('/')}>
        /
      </button>
      <button type="button" className="key-btn" onClick={() => sendKey('-')}>
        -
      </button>
      <button type="button" className="key-btn" onClick={() => sendKey('~')}>
        ~
      </button>
      <button type="button" className="key-btn" onClick={() => sendKey('>')}>
        &gt;
      </button>
      <button type="button" className="key-btn key-accent" onClick={onPaste} title="粘贴剪贴板">
        <ClipboardPaste size={14} />
      </button>
      <button
        type="button"
        className="key-btn key-accent"
        onClick={onOpenSnippets}
        title="快捷命令片段"
      >
        <BookMarked size={14} />
        <span>片段</span>
      </button>
    </div>
  );
};
