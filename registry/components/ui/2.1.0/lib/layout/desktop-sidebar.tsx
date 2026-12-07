import { PanelLeftClose, PanelLeftOpen, Pin, PinOff } from 'lucide-react';
import { useId, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';

export interface DesktopSidebarLabels {
  expand: string;
  collapse: string;
  pin: string;
  unpin: string;
  resize: string;
}

const labels: DesktopSidebarLabels = {
  expand: 'Expand sidebar',
  collapse: 'Collapse sidebar',
  pin: 'Pin sidebar',
  unpin: 'Unpin sidebar',
  resize: 'Resize sidebar',
};

const MIN_WIDTH = 180;
const MAX_WIDTH = 480;
const DEFAULT_WIDTH = 240;
const RAIL_WIDTH = 40;

function clampWidth(width: number) {
  return Math.max(MIN_WIDTH, Math.min(MAX_WIDTH, width));
}

export function DesktopSidebar({ children, text }: {
  children: ReactNode;
  text: Partial<DesktopSidebarLabels>;
}) {
  const copy = { ...labels, ...text };
  const [width, setWidth] = useState(DEFAULT_WIDTH);
  const [mode, setMode] = useState<'pinned' | 'collapsed' | 'auto'>('pinned');
  const [preview, setPreview] = useState(false);
  const toggle = useRef<HTMLButtonElement>(null);
  const root = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; width: number } | null>(null);
  const contentId = useId();
  const pinned = mode === 'pinned';
  const expanded = pinned || (mode === 'auto' && preview);

  function resizeByKey(event: KeyboardEvent<HTMLDivElement>) {
    const next = { ArrowLeft: width - 10, ArrowRight: width + 10, Home: MIN_WIDTH, End: MAX_WIDTH }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    setWidth(clampWidth(next));
  }

  function changeMode(next: typeof mode) {
    setMode(next);
    setPreview(false);
    toggle.current?.focus();
  }

  return (
    <div
      ref={root}
      className="relative z-10 min-h-0 max-[980px]:hidden"
      style={{ width: pinned ? width : RAIL_WIDTH }}
      onPointerEnter={(event) => {
        if (mode === 'auto' && event.pointerType === 'mouse') setPreview(true);
      }}
      onPointerLeave={() => {
        if (!root.current?.contains(document.activeElement) || document.activeElement === toggle.current) setPreview(false);
      }}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setPreview(false);
      }}
      onKeyDown={(event) => {
        if (mode === 'auto' && preview && event.key === 'Escape' && !event.defaultPrevented) {
          event.stopPropagation();
          setPreview(false);
          toggle.current?.focus();
        }
      }}
    >
      <div
        className="absolute inset-y-0 left-0 flex flex-col border-r border-[var(--ui-color-border)] bg-ui-surface"
        style={{ width: expanded ? width : RAIL_WIDTH }}
      >
        <div className="flex items-center gap-1 p-1">
          <button
            ref={toggle}
            className="miy-app-shell__tool"
            type="button"
            aria-label={expanded ? copy.collapse : copy.expand}
            title={expanded ? copy.collapse : copy.expand}
            aria-expanded={expanded}
            aria-controls={contentId}
            onClick={() => {
              if (expanded) changeMode('collapsed');
              else if (mode === 'auto') setPreview(true);
              else changeMode('pinned');
            }}
          >
            {expanded ? <PanelLeftClose size={16} /> : <PanelLeftOpen size={16} />}
          </button>
          {expanded && <button
            className="miy-app-shell__tool"
            type="button"
            aria-label={pinned ? copy.unpin : copy.pin}
            title={pinned ? copy.unpin : copy.pin}
            onClick={() => changeMode(pinned ? 'auto' : 'pinned')}
          >
            {pinned ? <PinOff size={16} /> : <Pin size={16} />}
          </button>}
        </div>
        <div id={contentId} hidden={!expanded} className="min-h-0 flex-1">{children}</div>
        {pinned && <div
          className="miy-app-shell__resize"
          role="separator"
          aria-orientation="vertical"
          aria-label={copy.resize}
          aria-controls={contentId}
          aria-valuenow={width}
          aria-valuemin={MIN_WIDTH}
          aria-valuemax={MAX_WIDTH}
          tabIndex={0}
          onKeyDown={resizeByKey}
          onPointerDown={(event) => {
            if (event.button !== 0 || !event.isPrimary) return;
            event.currentTarget.setPointerCapture(event.pointerId);
            event.currentTarget.focus();
            drag.current = { x: event.clientX, width };
          }}
          onPointerMove={(event) => {
            if (drag.current && event.currentTarget.hasPointerCapture(event.pointerId)) {
              setWidth(clampWidth(Math.round(drag.current.width + event.clientX - drag.current.x)));
            }
          }}
          onLostPointerCapture={() => { drag.current = null; }}
        />}
      </div>
    </div>
  );
}
