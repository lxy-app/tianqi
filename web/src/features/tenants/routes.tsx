import type { RouteObject } from 'react-router-dom';
import { RequirePlatformAdmin } from './RequirePlatformAdmin';

export const tenantsRoutes: RouteObject = {
  path: 'tenants',
  Component: RequirePlatformAdmin,
  children: [
    {
      index: true,
      lazy: async () => {
        const { TenantsPage } = await import('./TenantsPage');
        return { Component: TenantsPage };
      },
    },
    {
      path: ':tenantId',
      lazy: async () => {
        const { TenantDetailPage } = await import('./TenantDetailPage');
        return { Component: TenantDetailPage };
      },
    },
  ],
};
