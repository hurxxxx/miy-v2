import { useMemo, useState, type ComponentProps } from "react";
import { DirectoryPicker, type DirectoryProvider } from "@miy/ui";
import { isApiError } from "@miy/sdk";
import { useTranslation } from "react-i18next";

// The shared picker debounces server reads. In administrator forms, drop the
// previous candidates immediately so a click cannot race a change of recipients.
export function AdminDirectoryPicker({ provider, labels, ...props }: ComponentProps<typeof DirectoryPicker>) {
  const { t } = useTranslation("console");
  const [typed, setTyped] = useState("");
  const [answered, setAnswered] = useState("");
  const [denied, setDenied] = useState(false);
  const current = useMemo<DirectoryProvider>(() => ({
    async load(request) {
      if (request.query !== typed || request.signal.aborted) return { items: [], nextCursor: null };
      try {
        const page = await provider.load(request);
        if (!request.signal.aborted) {
          setAnswered(request.query);
          setDenied(false);
        }
        return page;
      } catch (error) {
        if (!request.signal.aborted) setDenied(isApiError(error) && error.status === 403);
        throw error;
      }
    },
  }), [provider, typed]);
  const waiting = typed !== answered;
  return <div className="contents" onChange={event => {
    if (event.target instanceof HTMLInputElement) setTyped(event.target.value.trim());
  }} onClick={({ target }) => {
    // The list opens on focus. A click must reopen it while the field keeps focus.
    if (target instanceof HTMLInputElement && target.getAttribute("aria-expanded") === "false") {
      target.blur();
      target.focus();
    }
  }}>
    <DirectoryPicker {...props} provider={current} labels={denied
      ? { ...labels, unavailable: t("paths.denied") } : waiting
      ? { ...labels, noMatches: labels?.loading ?? t("groups.loadingUsers") }
      : labels} />
  </div>;
}
