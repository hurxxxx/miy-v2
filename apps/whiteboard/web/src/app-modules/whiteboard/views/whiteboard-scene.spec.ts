import { describe, expect, it } from 'vitest';

import { selectedElementCount, type WhiteboardElement } from './whiteboard-scene';

function element(
  id: string,
  overrides: Partial<WhiteboardElement> = {},
): WhiteboardElement {
  return {
    id,
    type: 'rectangle',
    version: 1,
    versionNonce: 1,
    updated: 1,
    ...overrides,
  };
}

describe('whiteboard scene model', () => {
  it('counts only selected live elements', () => {
    expect(
      selectedElementCount(
        [
          element('a'),
          element('b', { isDeleted: true }),
          { type: 'anonymous' },
        ],
        { a: true, b: true, c: true },
      ),
    ).toBe(1);
  });
});
