export type AppRouteContext = { routeBase: string; spaceKey: string | null };

export function buildAppRoutePath(_context: AppRouteContext, path = ''): string {
  if (!path) return '/';
  return path.startsWith('/') ? path : `/${path}`;
}
