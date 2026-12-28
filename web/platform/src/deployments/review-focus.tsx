import { createContext, useContext, useLayoutEffect, useRef, type RefObject } from "react";

// Scoped to the signed-in shell. Only remember a review until the next
// list finishes loading, including when the browser Back button was used.
export const ReviewReturn = createContext<RefObject<string | null> | null>(null);

// Keep a single document.title writer in the signed-in shell. The route
// may unmount after the next list has already rendered.
export const ReviewTitle = createContext<(label: string | null) => void>(() => {});

export function useReviewTitle(label: string) {
  const setTitle = useContext(ReviewTitle);
  useLayoutEffect(() => {
    setTitle(label);
    return () => setTitle(null);
  }, [label, setTitle]);
}

export function useReviewListFocus(ready: boolean, focusOnEntry = false) {
  const from = useContext(ReviewReturn);
  const section = useRef<HTMLElement>(null);
  const arrived = useRef(false);
  useLayoutEffect(() => {
    if (!ready || arrived.current || !from) return;
    arrived.current = true;
    const id = from.current;
    from.current = null;
    // Opening production from the console overview replaces the signed-in
    // shell. Only move focus if that removed the previously focused control.
    if ((!id && !focusOnEntry) || document.activeElement !== document.body) return;
    const list = section.current;
    const row = id ? list?.querySelector<HTMLElement>(`a[data-review-id="${CSS.escape(id)}"]`) : null;
    // The request may no longer be in the queue or match the filter.
    (row ?? list ?? document.getElementById("platform-main"))?.focus();
  }, [ready, from, focusOnEntry]);
  return section;
}

export function ReviewHeading({ name }: { name: string }) {
  const heading = useRef<HTMLHeadingElement>(null);
  useLayoutEffect(() => {
    if (document.activeElement === document.body) heading.current?.focus({ preventScroll: true });
  }, []);
  return <h1 ref={heading} tabIndex={-1}>{name}</h1>;
}
