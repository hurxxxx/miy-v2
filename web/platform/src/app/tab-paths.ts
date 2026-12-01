import { createContext, useContext } from "react";
import { environmentPath } from "../lib/paths";

// Each signed-in shell owns its own map. Never persist frame locations or sessions.
export const TabPaths = createContext<ReadonlyMap<string, string>>(new Map());
export function useTabPath(environment: string, app: { appId: string; appInstanceId?: string | null }) {
  const base = environmentPath(environment, app);
  return useContext(TabPaths).get(base) ?? base;
}
