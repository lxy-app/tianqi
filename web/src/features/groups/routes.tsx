import type { RouteObject } from 'react-router-dom';

export const groupsRoutes: RouteObject = {
  path: 'groups',
  children: [
    {
      index: true,
      lazy: async () => {
        const { GroupsPage } = await import('./GroupsPage');
        return { Component: GroupsPage };
      },
    },
    {
      path: ':groupId',
      lazy: async () => {
        const { GroupDetailPage } = await import('./GroupDetailPage');
        return { Component: GroupDetailPage };
      },
    },
  ],
};
