import type { RouteObject } from 'react-router-dom';

export const overviewRoutes: RouteObject = {
  path: 'overview',
  lazy: async () => {
    const { OverviewPage } = await import('./OverviewPage');
    return { Component: OverviewPage };
  },
};
