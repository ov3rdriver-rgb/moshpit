import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';

/** A context menu at (x, y), moved back inside the window if it would spill off an edge. */
export function Popup({ x, y, children }: { x: number; y: number; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ left: x, top: y });
  useLayoutEffect(() => {
    const r = ref.current!.getBoundingClientRect(), pad = 8;
    setPos({
      left: Math.max(pad, Math.min(x, window.innerWidth - r.width - pad)),
      top: Math.max(pad, Math.min(y, window.innerHeight - r.height - pad)),
    });
  }, [x, y]);
  return (
    <div ref={ref} className="ctxmenu" role="menu" style={pos}>
      {children}
    </div>
  );
}
