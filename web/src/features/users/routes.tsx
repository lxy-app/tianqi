import type { RouteObject } from 'react-router-dom';

export const usersRoutes: RouteObject = {
  path: 'users',
  children: [
    {
      index: true,
      lazy: async () => {
        const { UsersPage } = await import('./UsersPage');
        return { Component: UsersPage };
      },
    },
    {
      path: ':userId',
      lazy: async () => {
        const { UserDetailPage } = await import('./UserDetailPage');
        return { Component: UserDetailPage };
      },
    },
  ],
};
