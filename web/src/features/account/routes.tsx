import type { RouteObject } from 'react-router-dom';

export const accountRoutes: RouteObject[] = [
  {
    path: 'models',
    lazy: async () => {
      const { ModelsPage } = await import('./ModelsPage');
      return { Component: ModelsPage };
    },
  },
  {
    path: 'api-keys',
    lazy: async () => {
      const { ApiKeysPage } = await import('./ApiKeysPage');
      return { Component: ApiKeysPage };
    },
  },
  {
    path: 'usage',
    lazy: async () => {
      const { UsagePage } = await import('./UsagePage');
      return { Component: UsagePage };
    },
  },
];
