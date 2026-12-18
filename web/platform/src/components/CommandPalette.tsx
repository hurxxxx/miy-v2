import { Fragment, useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { appMatcher } from "../lib/app-search";
import { ShortcutButton } from "./ShortcutButton";
import { Dialog, cn } from "@miy/ui";
import { ArrowRight, Search } from "lucide-react";
import { AppMark } from "../ui";
import type { AppBarAppItem } from "../layout/app-bar-model";
import { platformShortcut } from "@miy/frame-protocol";

/** Ctrl/⌘+K lists the app and platform links already available to the user. */
export type Command = {
  id: string;
  label: string;
  /** Shown after the label, e.g. the app ID or "설정". */
  hint?: string;
  appId?: string;
  item?: AppBarAppItem;
  keywords?: string;
  section?: string;
  run: () => void;
};

/** Raised when an app frame forwards the shortcut (app/AppFrame.tsx). */
export const COMMAND_PALETTE_EVENT = "miy:command-palette";

/** Opens on Ctrl/⌘+K in the portal document; frames forward the same keys. */
export function useCommandPaletteShortcut(open: () => void) {
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!platformShortcut(event) || event.repeat) return;
      event.preventDefault();
      open();
    };
    document.addEventListener("keydown", onKey);
    window.addEventListener(COMMAND_PALETTE_EVENT, open);
    return () => {
      document.removeEventListener("keydown", onKey);
      window.removeEventListener(COMMAND_PALETTE_EVENT, open);
    };
  }, [open]);
}

export function CommandPalette({
  open,
  onOpenChange,
  commands,
  library,
  onSearch,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  commands: Command[];
  library?: { count: number; open: () => void };
  /** Business portals: the typed text can also go to the integrated search (M12). */
  onSearch?: (query: string) => void;
}) {
  const { t } = useTranslation("portal");
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const selectedByKeyboard = useRef(false);
  const shown = useMemo<Command[]>(() => {
    const matches = appMatcher(query);
    const found = commands.filter(command => matches(command.label) || matches(command.hint ?? "") || matches(command.keywords ?? ""));
    if (query.trim()) {
      const rank = (command: Command) => Number(matches(command.label)) * 2 + Number(command.label === query.trim());
      found.sort((a, b) => rank(b) - rank(a));
    }
    const text = query.trim();
    return onSearch && text
      ? [...found, { id: "search-apps", label: t("commandPalette.searchApps", { query: text }), run: () => onSearch(text) }]
      : found;
  }, [commands, query, onSearch, t]);
  useEffect(() => {
    if (!open) return;
    setQuery("");
    setActive(0);
  }, [open]);
  useEffect(() => setActive(0), [query]);
  useEffect(() => {
    if (open && (selectedByKeyboard.current || active === 0))
      document.getElementById(`command-${shown[active]?.id}`)?.scrollIntoView({ block: "nearest" });
  }, [active, open, shown]);

  function choose(command: Command | undefined) {
    if (!command) return;
    onOpenChange(false);
    command.run();
  }
  function onKeyDown(event: ReactKeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (shown.length === 0) return;
      selectedByKeyboard.current = true;
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActive((current) => (current + step + shown.length) % shown.length);
    } else if (event.key === "Enter") {
      event.preventDefault();
      choose(shown[active]);
    }
  }

  const selected = shown[active];
  const counts = new Map<string, number>();
  if (!query.trim()) for (const { section } of shown) if (section) counts.set(section, (counts.get(section) ?? 0) + 1);
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t(library ? "desktop.palette" : "commandPalette.title")}
      contentClassName={library ? "portal-palette" : undefined}
      description={library ? undefined : t("commandPalette.description")}
      closeLabel={t("commandPalette.close")}
      maxWidth="max-w-xl"
    >
      <div className={library ? "palette-query" : undefined}>
      {library && <Search size={17} aria-hidden />}
      <input
        ref={input}
        autoFocus
        className="app-field-input"
        role="combobox"
        aria-expanded="true"
        aria-controls="command-palette-list"
        aria-activedescendant={shown[active] ? `command-${shown[active].id}` : undefined}
        aria-label={t("commandPalette.search")}
        placeholder={t(library ? "desktop.paletteHint" : "commandPalette.placeholder")}
        value={query}
        onChange={(event) => setQuery(event.target.value)}
        onKeyDown={onKeyDown}
      />
      </div>
      <ul id="command-palette-list" role="listbox" aria-label={t("commandPalette.results")} className="mt-3 max-h-80 overflow-y-auto">
        {shown.map((command, index) => (
          <Fragment key={command.id}>
          {!query.trim() && command.section && shown[index - 1]?.section !== command.section &&
            <li className="palette-group" role="presentation">{command.section} <span>{counts.get(command.section)}</span></li>}
          <li
            id={`command-${command.id}`}
            role="option"
            aria-selected={index === active}
            className={cn(
              "app-menu-item cursor-pointer rounded-md",
              index === active && "bg-app-surface-hover",
            )}
            onMouseMove={() => { selectedByKeyboard.current = false; setActive(index); }}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => choose(command)}
          >
            {command.item && <AppMark size="sm" iconKey={command.item.iconKey} mark={command.item.mark} colorKey={command.item.id} />}
            <span className="min-w-0 flex-1 truncate">
              {command.label}
              {command.hint && <span className="command-hint">{command.hint}</span>}
            </span>
            {library && <ArrowRight size={15} aria-hidden />}
          </li>
          </Fragment>
        ))}
        {shown.length === 0 ? (
          <li role="option" aria-selected="false" aria-disabled="true" className="app-menu-item app-menu-item-muted">
            {t("commandPalette.empty")}
          </li>
        ) : null}
      </ul>
      {library && (
        <div className="palette-footer">
          <span>{t("desktop.paletteHelp")}</span>
          {selected?.appId && <ShortcutButton appId={selected.appId} title={selected.label} showLabel />}
          <button type="button" onClick={() => { onOpenChange(false); library.open(); }}>
            {t("shortcuts.allApps", { count: library.count })}<ArrowRight size={14} aria-hidden />
          </button>
        </div>
      )}
    </Dialog>
  );
}
