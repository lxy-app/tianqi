import type { RouteObject } from 'react-router-dom';

export const governanceRoutes: RouteObject = {
  path: 'access',
  lazy: async () => {
    const { AccessGovernancePage } = await import('./AccessGovernancePage');
    return { Component: AccessGovernancePage };
  },
};
