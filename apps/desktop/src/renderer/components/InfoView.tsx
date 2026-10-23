// The info view (as in Ableton's bottom-left corner): explains whatever the pointer is over, from its tooltip.
import { useEffect, useState } from 'react';

const KEY = 'moshpit.info';

/** The tooltip text for an element: its own or its nearest ancestor's `title` / `data-info`. */
function infoFor(el: Element | null): { head: string; body: string } | null {
  const at = el?.closest('[title],[data-info]');
  if (!at) return null;
  const text = (at.getAttribute('data-info') || at.getAttribute('title') || '').trim();
  if (!text) return null;
  // "Name: what it does" splits into a heading and the explanation.
  const m = /^([^:.]{1,32}):\s+(.+)$/s.exec(text);
  if (m) return { head: m[1], body: m[2] };
  const label = (at.getAttribute('aria-label') || (at.textContent ?? '')).trim();
  return { head: label.length > 0 && label.length <= 32 && label !== text ? label : '', body: text };
}

export function InfoView() {
  const [open, setOpen] = useState(() => {
    try {
      return localStorage.getItem(KEY) !== 'off';
    } catch {
      return true;
    }
  });
  const [info, setInfo] = useState<{ head: string; body: string } | null>(null);
  useEffect(() => {
    if (!open) return;
    const over = (e: MouseEvent) => setInfo(infoFor(e.target as Element));
    document.addEventListener('mouseover', over);
    return () => document.removeEventListener('mouseover', over);
  }, [open]);
  const toggle = () => {
    setOpen(!open);
    try {
      localStorage.setItem(KEY, open ? 'off' : 'on');
    } catch {
      /* not saved */
    }
  };
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === '?' && !(e.target as Element).closest('input,textarea,select')) toggle();
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  });
  return (
    <div className={'infoview' + (open ? '' : ' closed')} aria-live="polite">
      <button type="button" className="infotoggle" onClick={toggle} title="Show or hide the info view (?)" data-info="Info view: shows what the control under the pointer does. Press ? to show or hide it.">
        {open ? '▾ info' : '▸ info'}
      </button>
      {open && (
        <div className="infobody">
          {info ? (
            <>
              {info.head && <b>{info.head}</b>}
              <p>{info.body}</p>
            </>
          ) : (
            <p className="muted">Point at anything to see what it does. New here? Press F1 for the quick guide.</p>
          )}
        </div>
      )}
    </div>
  );
}
