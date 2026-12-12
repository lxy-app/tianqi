import { apiFetch } from '../../shared/api/client';
import type { AuditEventsResponse } from '../users/types';
export type { AuditEventsResponse } from '../users/types';
export interface AuditEventsQuery {
  page: number;
  page_size: number;
  user_id?: string;
  actor_id?: string;
  from?: string;
  to?: string;
}


export function listAuditEvents(
  query: AuditEventsQuery,
  signal?: AbortSignal,
) {
  const params = new URLSearchParams();
  Object.entries(query).forEach(([key, value]) => {
    if (value !== undefined && value !== '') {
      params.set(key, String(value));
    }
  });
  const suffix = params.size > 0 ? `?${params.toString()}` : '';

  return apiFetch<AuditEventsResponse>(`/audit-events${suffix}`, { signal });
}
