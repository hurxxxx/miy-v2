export type WhiteboardElement = Record<string, unknown> & {
  id?: string;
  version?: number;
  versionNonce?: number;
  updated?: number;
  isDeleted?: boolean;
};

export function selectedElementCount(
  elements: readonly unknown[],
  selectedElementIds: unknown,
): number {
  if (!selectedElementIds || typeof selectedElementIds !== 'object') return 0;
  let count = 0;
  for (const element of elements) {
    const id = elementId(element);
    if (!id) continue;
    if (
      (selectedElementIds as Record<string, unknown>)[id] === true &&
      !(element as WhiteboardElement).isDeleted
    ) {
      count += 1;
    }
  }
  return count;
}

export function elementId(element: unknown): string | null {
  if (!element || typeof element !== 'object') return null;
  const id = (element as WhiteboardElement).id;
  return typeof id === 'string' && id ? id : null;
}
