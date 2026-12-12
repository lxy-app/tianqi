import { sameOriginFetch } from '../../shared/api/client';
import type { Session } from './types';

export function getSession() {
  return sameOriginFetch<Session>('/auth/session');
}

export function logout() {
  return sameOriginFetch<void>('/auth/logout', { method: 'POST' });
}
