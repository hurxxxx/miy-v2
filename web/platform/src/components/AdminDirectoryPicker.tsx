import { useMemo, useState, type ComponentProps } from "react";
import { DirectoryPicker, type DirectoryProvider } from "@miy/ui";
import { useTranslation } from "react-i18next";

// The shared picker debounces server reads. In administrator forms, drop the
// previous candidates immediately so a click cannot race a change of recipients.
export function AdminDirectoryPicker({ provider, labels, ...props }: ComponentProps<typeof DirectoryPicker>) {
  const { t } = useTranslation("console");
  const [typed, setTyped] = useState("");
  const [answered, setAnswered] = useState("");
  const current = useMemo<DirectoryProvider>(() => ({
    async load(request) {
      if (request.query !== typed || request.signal.aborted) return { items: [], nextCursor: null };
      const page = await provider.load(request);
      if (!request.signal.aborted) setAnswered(request.query);
      return page;
    },
  }), [provider, typed]);
  const waiting = typed !== answered;
  return <div className="contents" onChange={event => {
    if (event.target instanceof HTMLInputElement) setTyped(event.target.value.trim());
  }}>
    <DirectoryPicker {...props} provider={current} labels={waiting
      ? { ...labels, noMatches: labels?.loading ?? t("groups.loadingUsers") }
      : labels} />
  </div>;
}
