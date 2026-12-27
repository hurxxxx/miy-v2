export type PickerProjectionOptions<TItem> = {
  items: readonly TItem[];
  excludeIds?: readonly string[];
  getItemId: (item: TItem) => string;
  limit?: number;
  matchesQuery?: (item: TItem, normalizedQuery: string) => boolean;
  query?: string;
};

export function projectPickerItems<TItem>({
  items,
  excludeIds = [],
  getItemId,
  limit = 50,
  matchesQuery,
  query = '',
}: PickerProjectionOptions<TItem>): TItem[] {
  const excluded = new Set(excludeIds);
  const normalizedQuery = query.trim().toLowerCase();
  return items.reduce<TItem[]>((result, item) => {
    if (result.length >= limit || excluded.has(getItemId(item))) {
      return result;
    }
    if (
      normalizedQuery
      && matchesQuery
      && !matchesQuery(item, normalizedQuery)
    ) {
      return result;
    }
    result.push(item);
    return result;
  }, []);
}
