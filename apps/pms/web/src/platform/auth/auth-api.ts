import type { PmsCurrentUser } from './current-user';

/** Role comparisons used by the PMS screens. */
export type AuthUser = PmsCurrentUser;

const TEAM_ROLE_RANK: Record<string, number> = {
  viewer: 10,
  member: 20,
  admin: 30,
  owner: 40,
};

export function teamRoleAllows(
  role: string | null | undefined,
  minRole: keyof typeof TEAM_ROLE_RANK,
): boolean {
  return roleRankAllows(TEAM_ROLE_RANK, role, minRole);
}

function roleRankAllows<TRole extends string>(
  ranks: Record<TRole, number>,
  role: string | null | undefined,
  minRole: TRole,
): boolean {
  if (!role) {
    return false;
  }

  return ((ranks as Record<string, number>)[role] ?? -1) >= ranks[minRole];
}

export function hasWorkspaceMembership(
  user: PmsCurrentUser | null | undefined,
  _workspaceSlug?: string | null,
): boolean {
  return Boolean(user);
}
