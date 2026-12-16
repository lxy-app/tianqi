import type { RouteObject } from 'react-router-dom';

export const assetsRoutes: RouteObject = {
  path: 'assets',
  children: [
    {
      index: true,
      lazy: async () => {
        const { AssetsPage } = await import('./AssetsPage');
        return { Component: AssetsPage };
      },
    },
    {
      path: ':kind/:id',
      lazy: async () => {
        const { AssetDetailPage } = await import('./AssetDetailPage');
        return { Component: AssetDetailPage };
      },
    },
  ],
};
