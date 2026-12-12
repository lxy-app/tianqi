import type { RouteObject } from 'react-router-dom';

export const auditRoutes: RouteObject = {
  path: 'audit-events',
  lazy: async () => {
    const { AuditEventsPage } = await import('./AuditEventsPage');
    return { Component: AuditEventsPage };
  },
};
