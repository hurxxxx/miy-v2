import * as Dialog from '@radix-ui/react-dialog';
import { Menu, X } from 'lucide-react';
import { useEffect, useState, type ReactNode } from 'react';

import { cn } from '../utils/cn';
import { DesktopSidebar, type DesktopSidebarLabels } from './desktop-sidebar';

export type { DesktopSidebarLabels } from './desktop-sidebar';

interface MobileSidebarConfig {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  label?: string;
  closeLabel?: string;
  brandEyebrow?: string;
  brandTitle?: string;
}

export interface AppShellProps {
  sidebar: ReactNode;
  header?: ReactNode;
  children: ReactNode;
  className?: string;
  /** Enable a resizable sidebar with collapse, pin and temporary preview controls. */
  desktopSidebar?: Partial<DesktopSidebarLabels>;
  mobileSidebar?: MobileSidebarConfig;
}

export function AppShell({
  sidebar,
  header,
  children,
  className,
  desktopSidebar,
  mobileSidebar,
}: AppShellProps) {
  return (
    <div className={cn(
      'grid h-screen grid-cols-[auto_minmax(0,1fr)] bg-ui-bg max-[980px]:h-auto max-[980px]:grid-cols-1',
      className,
    )}>
      {desktopSidebar
        ? <DesktopSidebar text={desktopSidebar}>{sidebar}</DesktopSidebar>
        : <div className="min-h-0 w-[228px] max-[980px]:hidden">{sidebar}</div>}
      <main className="ui-scrollbar grid min-h-0 min-w-0 grid-cols-1 content-start gap-0 overflow-y-auto px-4 pb-4 pt-0 max-[980px]:overflow-visible max-[980px]:px-4 max-[980px]:pb-4 max-[980px]:pt-0">
        {mobileSidebar && <MobileSidebar config={mobileSidebar}>{sidebar}</MobileSidebar>}
        <div className="miy-app-shell__content grid w-full min-w-0 max-w-[1500px] grid-cols-1 gap-2 pt-1.5 max-[980px]:gap-2 max-[980px]:pt-0">
          {header}
          {children}
        </div>
      </main>
    </div>
  );
}

function MobileSidebar({ config, children }: { config: MobileSidebarConfig; children: ReactNode }) {
  const [narrow, setNarrow] = useState<boolean | null>(null);
  useEffect(() => {
    const media = window.matchMedia?.('(max-width: 980px)');
    if (!media) {
      setNarrow(window.innerWidth <= 980);
      return;
    }
    const update = () => setNarrow(media.matches);
    update();
    media.addEventListener('change', update);
    return () => media.removeEventListener('change', update);
  }, []);
  const { open, onOpenChange } = config;
  useEffect(() => {
    if (narrow === false && open) onOpenChange(false);
  }, [narrow, open, onOpenChange]);

  const label = config.label ?? 'Menu';
  return (
    <Dialog.Root open={narrow === true && open} onOpenChange={onOpenChange}>
      <div className="sticky top-0 z-30 -mx-4 hidden items-center justify-between border-b border-[var(--ui-color-border)] bg-ui-bg/94 px-4 py-2.5 backdrop-blur max-[980px]:flex">
        <div>
          {config.brandEyebrow && <div className="text-[length:var(--ui-text-overline)] font-semibold uppercase tracking-[0.08em] text-[var(--ui-color-ink-subtle)]">{config.brandEyebrow}</div>}
          {config.brandTitle && <div className="text-[length:var(--ui-text-h3)] font-semibold text-[var(--ui-color-ink)]">{config.brandTitle}</div>}
        </div>
        <Dialog.Trigger asChild>
          <button
            className="ui-primitive-control-body-sm inline-flex items-center gap-2 rounded-[var(--ui-radius-sm)] border border-[var(--ui-color-border)] bg-ui-surface px-2.5 py-1.5 font-semibold text-[var(--ui-color-ink)]"
            aria-label={label}
            type="button"
          >
            <Menu aria-hidden size={16} />{config.label}
          </button>
        </Dialog.Trigger>
      </div>
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-40 bg-ui-static-black/45" />
        <Dialog.Content aria-describedby={undefined} className="fixed inset-y-0 left-0 z-50 flex h-dvh w-[min(86vw,320px)] flex-col bg-ui-surface shadow-[var(--ui-shadow-lg)]">
          <Dialog.Title className="sr-only">{label}</Dialog.Title>
          <Dialog.Close asChild>
            <button className="miy-app-shell__tool m-1 self-end" type="button" aria-label={config.closeLabel ?? 'Close sidebar'}>
              <X size={16} />
            </button>
          </Dialog.Close>
          <div className="min-h-0 flex-1">{children}</div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
