import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { listAuditEvents } from './api';
import type { AuditEventsQuery } from './api';

export const auditEventsQueryKey = ['admin', 'audit-events'] as const;

export function useAuditEventsQuery(query: AuditEventsQuery) {
  return useQuery({
    queryKey: [...auditEventsQueryKey, query] as const,
    queryFn: ({ signal }) => listAuditEvents(query, signal),
    placeholderData: keepPreviousData,
  });
}
