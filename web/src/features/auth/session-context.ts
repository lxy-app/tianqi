import { createContext, useContext } from 'react';
import type { Session } from './types';

export const SessionContext = createContext<Session | null>(null);

export function useSession() {
  const session = useContext(SessionContext);
  if (!session) {
    throw new Error('useSession 必须在 RequireAuth 内使用。');
  }
  return session;
}
