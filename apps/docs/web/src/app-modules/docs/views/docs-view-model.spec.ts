import { describe, expect, it } from 'vitest';

import type {
  DocsHubItem,
  DocsPageItem,
} from '../api/docs-api';
import {
  DOCS_HTML_ZOOM_MAX,
  DOCS_HTML_ZOOM_MIN,
  DOCS_HTML_ZOOM_STEP,
  applyUpdatedDocsPage,
  buildDocsPagesById,
  buildDocsReadModeProjection,
  bumpDocsContentEditorVersion,
  clampDocsHtmlZoom,
  countDocsPageChildren,
  docsAuthorInitials,
  DOC_TEXT_UPLOAD_MAX_BYTES,
  flattenDocsReadModePages,
  formatDocsReadPagePosition,
  isDocsTextUploadTooLarge,
  removeDocsPageSubtree,
  resolveDefaultDocsCreateLocation,
  resolveDocsCreateLocationValue,
  resolveDocsPageSelection,
  resolveDocsCreatePrimaryTarget,
  resolveDocsPageAuthorName,
  summarizeDocsPageCollection,
  updateDocsPageContentBlocks,
} from './docs-view-model';

function page(overrides: Partial<DocsPageItem> = {}): DocsPageItem {
  return {
    id: 'page-1',
    doc_id: 'doc-1',
    title: 'Page',
    parent_id: null,
    sort_order: 1000,
    depth: 0,
    content_format: 'block',
    content_blocks: [],
    content_text: null,
    can_edit: true,
    trashed_at: null,
    created_at: '2026-05-30T00:00:00Z',
    updated_at: '2026-05-30T00:00:00Z',
    ...overrides,
  } as DocsPageItem;
}

function doc(overrides: Partial<DocsHubItem> = {}): DocsHubItem {
  return {
    id: 'doc-1',
    title: 'Doc',
    page_count: 0,
    content_format: 'block',
    can_edit: true,
    ...overrides,
  } as DocsHubItem;
}

describe('docs view model', () => {
  it('resolves docs create default location from active category', () => {
    expect(resolveDefaultDocsCreateLocation('all')).toBe('workspace');
    expect(resolveDefaultDocsCreateLocation('private')).toBe('private');
  });

  it('maps docs create locations to primary targets', () => {
    expect(
      resolveDocsCreatePrimaryTarget('private', 'workspace-1'),
    ).toBeNull();
    expect(
      resolveDocsCreatePrimaryTarget('workspace', 'workspace-1'),
    ).toEqual({
      app: 'docs',
      type: 'workspace_sidebar',
      id: 'workspace-1',
    });
    expect(
      resolveDocsCreatePrimaryTarget('space:space-1', 'workspace-1'),
    ).toEqual({
      app: 'pms',
      type: 'space',
      id: 'space-1',
    });
    expect(resolveDocsCreatePrimaryTarget('workspace', null)).toBeNull();
    expect(
      resolveDocsCreatePrimaryTarget('unknown', 'workspace-1'),
    ).toBeNull();
  });

  it('maps primary targets back to docs create location values', () => {
    expect(resolveDocsCreateLocationValue(null)).toBe('private');
    expect(
      resolveDocsCreateLocationValue({
        app: 'docs',
        type: 'workspace_sidebar',
        id: 'workspace-1',
      }),
    ).toBe('workspace');
    expect(
      resolveDocsCreateLocationValue({
        app: 'pms',
        type: 'space',
        id: 'space-1',
      }),
    ).toBe('space:space-1');
    expect(
      resolveDocsCreateLocationValue({
        app: 'unknown',
        type: 'target',
        id: 'target-1',
      }),
    ).toBe('private');
  });

  it('uses the active page author before the document author', () => {
    expect(
      resolveDocsPageAuthorName(
        page({ created_by_name: 'Page Author' }),
        doc({ created_by_name: 'Doc Owner' }),
      ),
    ).toBe('Page Author');
    expect(
      resolveDocsPageAuthorName(
        page({ created_by_name: '   ' }),
        doc({ created_by_name: 'Doc Owner' }),
      ),
    ).toBe('Doc Owner');
    expect(docsAuthorInitials('Page Author')).toBe('PA');
  });

  it('updates page block content without changing sibling pages', () => {
    const first = page({ id: 'page-1', title: 'First' });
    const second = page({ id: 'page-2', title: 'Second' });
    const blocks = [{ content: 'Updated block' }];

    const updated = updateDocsPageContentBlocks(
      [first, second],
      first.id,
      blocks,
    );

    expect(updated[0]).toEqual({ ...first, content_blocks: blocks });
    expect(updated[1]).toBe(second);
  });

  it('applies server-updated pages', () => {
    const first = page({ id: 'page-1', content_text: 'old' });
    const second = page({ id: 'page-2', content_text: 'sibling' });
    const serverUpdated = page({
      ...first,
      content_text: 'saved',
      updated_at: '2026-05-30T00:01:00Z',
    });

    expect(applyUpdatedDocsPage([first, second], serverUpdated)).toEqual([
      serverUpdated,
      second,
    ]);
  });

  it('bumps editor versions independently per page', () => {
    expect(bumpDocsContentEditorVersion({}, 'page-1')).toEqual({ 'page-1': 1 });
    expect(
      bumpDocsContentEditorVersion({ 'page-1': 2, 'page-2': 4 }, 'page-1'),
    ).toEqual({ 'page-1': 3, 'page-2': 4 });
  });

  it('keeps upload size checks as model policy', () => {
    expect(isDocsTextUploadTooLarge(DOC_TEXT_UPLOAD_MAX_BYTES)).toBe(false);
    expect(isDocsTextUploadTooLarge(DOC_TEXT_UPLOAD_MAX_BYTES + 1)).toBe(true);
  });

  it('builds page lookups without cloning pages', () => {
    const first = page({ id: 'page-1' });
    const second = page({ id: 'page-2' });

    const byId = buildDocsPagesById([first, second]);

    expect(byId.get(first.id)).toBe(first);
    expect(byId.get(second.id)).toBe(second);
  });

  it('counts direct page children only', () => {
    const root = page({ id: 'root' });
    const child = page({ id: 'child', parent_id: root.id });
    const sibling = page({ id: 'sibling', parent_id: root.id });
    const grandchild = page({ id: 'grandchild', parent_id: child.id });

    const counts = countDocsPageChildren([root, child, sibling, grandchild]);

    expect(counts.get(root.id)).toBe(2);
    expect(counts.get(child.id)).toBe(1);
    expect(counts.get(sibling.id)).toBeUndefined();
  });

  it('falls back to the first page when the requested page is missing', () => {
    const pages = [page({ id: 'page-1' }), page({ id: 'page-2' })];

    expect(resolveDocsPageSelection(pages, 'page-2')).toBe('page-2');
    expect(resolveDocsPageSelection(pages, 'missing')).toBe('page-1');
    expect(resolveDocsPageSelection(pages, null)).toBe('page-1');
    expect(resolveDocsPageSelection([], 'page-1')).toBeNull();
  });

  it('summarizes page collections without trashed pages', () => {
    const root = page({ id: 'root', content_format: 'block' });
    const child = page({ id: 'child', content_format: 'html' });
    const trashed = page({ id: 'trashed', trashed_at: '2026-05-30T00:00:00Z' });

    expect(summarizeDocsPageCollection([root, child, trashed])).toEqual({
      page_count: 2,
      content_format: 'mixed',
    });
  });

  it('removes a page subtree and reports the updated collection summary', () => {
    const root = page({ id: 'root' });
    const child = page({ id: 'child', parent_id: root.id });
    const grandchild = page({ id: 'grandchild', parent_id: child.id });
    const sibling = page({ id: 'sibling', content_format: 'html' });

    const result = removeDocsPageSubtree(
      [root, child, grandchild, sibling],
      root.id,
    );

    expect(result.pages).toEqual([sibling]);
    expect(result.removedIds).toEqual(new Set(['root', 'child', 'grandchild']));
    expect(result.summary).toEqual({
      page_count: 1,
      content_format: 'html',
    });
  });

  it('projects read-mode pages depth-first with sibling sorting', () => {
    const rootB = page({ id: 'root-b', title: 'B', sort_order: 20 });
    const rootA = page({ id: 'root-a', title: 'A', sort_order: 10 });
    const childB = page({
      id: 'child-b',
      parent_id: rootA.id,
      title: 'B',
      sort_order: 1,
    });
    const childA = page({
      id: 'child-a',
      parent_id: rootA.id,
      title: 'A',
      sort_order: 1,
    });
    const grandchild = page({
      id: 'grandchild',
      parent_id: childA.id,
      title: 'Grandchild',
      sort_order: 1,
      content_format: 'html',
    });

    expect(
      flattenDocsReadModePages([rootB, childB, grandchild, rootA, childA]).map(
        ({ page: item, depth, format }) => [item.id, depth, format],
      ),
    ).toEqual([
      ['root-a', 0, 'block'],
      ['child-a', 1, 'block'],
      ['grandchild', 2, 'html'],
      ['child-b', 1, 'block'],
      ['root-b', 0, 'block'],
    ]);
  });

  it('projects read-mode active page fallback and format', () => {
    const blockPage = page({
      id: 'block-page',
      content_format: 'block',
      sort_order: 10,
    });
    const htmlPage = page({
      id: 'html-page',
      content_format: 'html',
      sort_order: 20,
    });

    expect(
      buildDocsReadModeProjection({
        pages: [blockPage, htmlPage],
        selectedPageId: htmlPage.id,
      }),
    ).toMatchObject({
      activeIndex: 1,
      activePage: htmlPage,
      activeFormat: 'html',
    });

    expect(
      buildDocsReadModeProjection({
        pages: [blockPage, htmlPage],
        selectedPageId: 'missing',
      }),
    ).toMatchObject({
      activeIndex: 0,
      activePage: blockPage,
      activeFormat: 'block',
    });

    expect(
      buildDocsReadModeProjection({ pages: [], selectedPageId: null }),
    ).toMatchObject({
      activeIndex: 0,
      activePage: null,
      activeFormat: 'block',
    });
  });

  it('formats read-mode page position and clamps html zoom', () => {
    expect(formatDocsReadPagePosition(1, 5)).toBe('2 / 5');
    expect(clampDocsHtmlZoom(DOCS_HTML_ZOOM_MIN - DOCS_HTML_ZOOM_STEP)).toBe(
      DOCS_HTML_ZOOM_MIN,
    );
    expect(clampDocsHtmlZoom(DOCS_HTML_ZOOM_MAX + DOCS_HTML_ZOOM_STEP)).toBe(
      DOCS_HTML_ZOOM_MAX,
    );
    expect(clampDocsHtmlZoom(1.234)).toBe(1.23);
  });
});
