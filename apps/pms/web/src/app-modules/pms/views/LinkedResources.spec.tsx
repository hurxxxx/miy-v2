import { cleanup, fireEvent, screen } from '@testing-library/react';
import type { AppRuntime } from '@miy/sdk';
import { afterEach, expect, it, vi } from 'vitest';

import { createTestRuntime, renderWithRuntime } from '../../../test-utils/runtime';
import { LinkedResources, linkedResourceUrl } from './LinkedResources';

vi.mock('react-i18next', () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

afterEach(cleanup);

const doc = { id: '19b12a75-7d99-4ebf-b56b-2735caee6d98', title: 'Design notes', space_id: 'engineering' };
const linkId = '1b74fe40-2d53-4bc2-a52d-5d41cc91b2e3';
const portalUrl = () => 'https://dev.example/environments/dev/apps/pms/';

it('opens the target resource in the current portal environment and owning space', () => {
  expect(linkedResourceUrl(portalUrl, 'docs', doc.id, doc.space_id)).toBe(
    `https://dev.example/environments/dev/apps/docs/${doc.id}?space=engineering`,
  );
  expect(linkedResourceUrl(portalUrl, 'whiteboard', '../other', 'global')).toBeNull();
  const canonical = () => 'https://portal.example/a/0067fb8b-7eb8-4185-9a3e-609658c3302f/';
  expect(linkedResourceUrl(canonical, 'docs', doc.id, 'global', 'prod')).toBe(
    'https://portal.example/environments/prod/apps/docs/' + doc.id,
  );
  expect(linkedResourceUrl(canonical, 'whiteboard', doc.id, 'design & tools', 'dev')).toBe(
    'https://portal.example/environments/dev/apps/whiteboard/' + doc.id + '?space=design+%26+tools',
  );
  expect(linkedResourceUrl(canonical, 'docs', doc.id, 'global')).toBeNull();
  const previewUrl = () => new URL('/apps/pms/', window.location.origin).href;
  expect(linkedResourceUrl(previewUrl, 'docs', doc.id, 'global')).toBeNull();
});

it('loads links on demand and selects a document from the target space', async () => {
  const ownerPath = '/v1/pms/resource-links/task/task-1';
  const linked = { ...doc, link_id: linkId };
  let items: typeof linked[] = [];
  const api = vi.fn(async (path: string, init?: RequestInit) => {
    if (path === ownerPath + '/spaces') return [{ id: doc.space_id, name: 'Engineering' }];
    if (path.startsWith(ownerPath + '/candidates?')) {
      return path.includes('space=engineering') ? { items: [doc], total: 1 } : { items: [], total: 0 };
    }
    if (init?.method === 'PUT') items = [linked];
    if (init?.method === 'DELETE') items = [];
    return { items, unavailable_links: [] };
  });
  const runtime = createTestRuntime({
    api: api as AppRuntime['api'], portalUrl,
  });
  renderWithRuntime(<LinkedResources scope="task" ownerId="task-1" canEdit />, { runtime });
  expect(api).not.toHaveBeenCalled();
  const disclosure = screen.getByText('pms.resourceLinks.docs').closest('details')!;
  disclosure.open = true;
  fireEvent(disclosure, new Event('toggle'));
  await screen.findByText('pms.resourceLinks.empty');
  fireEvent.click(screen.getByRole('button', { name: 'pms.resourceLinks.pick' }));
  await screen.findByRole('option', { name: 'Engineering' });
  fireEvent.change(screen.getByRole('combobox', { name: 'pms.resourceLinks.space' }), { target: { value: doc.space_id } });
  fireEvent.click(await screen.findByRole('button', { name: 'pms.resourceLinks.attach' }));
  expect(api).toHaveBeenCalledWith(`${ownerPath}/${doc.id}`, { method: 'PUT' });
  expect((await screen.findByRole('link', { name: doc.title })).getAttribute('href')).toBe(
    `https://dev.example/environments/dev/apps/docs/${doc.id}?space=engineering`,
  );
  fireEvent.click(screen.getByRole('button', { name: 'pms.resourceLinks.unlink' }));
  await screen.findByText('pms.resourceLinks.empty');
  expect(api).toHaveBeenCalledWith(`${ownerPath}/links/${linkId}`, { method: 'DELETE' });
});

it('can remove an unavailable link without exposing the target or its title', async () => {
  const api = vi.fn(async (_path: string, init?: RequestInit) => ({
    items: [], unavailable_links: init?.method === 'DELETE' ? [] : [linkId],
  }));
  const runtime = createTestRuntime({ api: api as AppRuntime['api'], portalUrl });
  renderWithRuntime(<LinkedResources scope="task" ownerId="task-1" canEdit />, { runtime });
  const disclosure = screen.getByText('pms.resourceLinks.docs').closest('details')!;
  disclosure.open = true;
  fireEvent(disclosure, new Event('toggle'));
  expect(screen.queryByRole('link')).toBeNull();
  fireEvent.click(await screen.findByRole('button', { name: 'pms.resourceLinks.unlinkUnavailable' }));
  expect(api).toHaveBeenCalledWith(`/v1/pms/resource-links/task/task-1/links/${linkId}`, { method: 'DELETE' });
});

it('resolves titles from the PMS server in preview without generating a localhost link', async () => {
  const api = vi.fn(async () => ({items:[{ ...doc, link_id:linkId }], unavailable_links: []}));
  const runtime = createTestRuntime({ api: api as AppRuntime['api'], portalUrl: () => window.location.href });
  renderWithRuntime(<LinkedResources scope="task" ownerId="task-2" canEdit={false} />, { runtime });
  const disclosure = screen.getByText('pms.resourceLinks.docs').closest('details')!;
  disclosure.open = true;
  fireEvent(disclosure, new Event('toggle'));
  expect(await screen.findByText(doc.title)).toBeTruthy();
  expect(screen.queryByRole('link')).toBeNull();
  expect(api).toHaveBeenCalledWith('/v1/pms/resource-links/task/task-2', expect.anything());
});
