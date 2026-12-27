import { describe, expect, it } from 'vitest';

import { projectPickerItems } from './picker-model';

type Item = {
  id: string;
  title: string;
};

function item(id: string, title = `Item ${id}`): Item {
  return { id, title };
}

describe('picker-model', () => {
  it('projects items by exclusion, normalized query, and limit in input order', () => {
    const items = [
      item('excluded', 'Launch planning'),
      item('one', 'Launch planning'),
      item('two', 'Operations sync'),
      item('three', 'LAUNCH review'),
    ];

    expect(
      projectPickerItems({
        items,
        excludeIds: ['excluded'],
        getItemId: (candidate) => candidate.id,
        limit: 2,
        matchesQuery: (candidate, query) =>
          candidate.title.toLowerCase().includes(query),
        query: ' launch ',
      }),
    ).toEqual([items[1], items[3]]);
  });

  it('supports projection without local query filtering', () => {
    const items = [
      item('excluded', 'Launch planning'),
      item('one', 'Operations sync'),
      item('two', 'Roadmap'),
    ];

    expect(
      projectPickerItems({
        items,
        excludeIds: ['excluded'],
        getItemId: (candidate) => candidate.id,
        limit: 2,
        query: 'launch',
      }),
    ).toEqual([items[1], items[2]]);
  });
});
