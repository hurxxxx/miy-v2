import { PMS_WORKSPACE_KEY } from '../runtime/app-location';

/** Resolve app-relative routes within the PMS frame. */
export function buildWorkspaceAppPath(
  _workspaceSlug: string,
  _appId: string,
  suffix = '',
): string {
  if (!suffix) return '/';
  return suffix.startsWith('/') ? suffix : `/${suffix}`;
}

/** The app root: there is one PMS per installation. */
export function resolveDefaultWorkspaceAppPath(
  _user: unknown,
  _appId: string,
  suffix = '',
): string {
  return buildWorkspaceAppPath(PMS_WORKSPACE_KEY, 'pms', suffix);
}

export function getCurrentWorkspaceSlug(): string {
  return PMS_WORKSPACE_KEY;
}

/** A `?workspace=` query never selects anything in miy. */
export function getWorkspaceBySlug(
  _user: unknown,
  slug: string | null | undefined,
): { slug: string } | null {
  return slug === PMS_WORKSPACE_KEY ? { slug } : null;
}
