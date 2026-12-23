import { RouterProvider, createBrowserRouter } from 'react-router-dom';
import { Navigate } from 'react-router-dom';
import type { RouteObject } from 'react-router-dom';
import { accountRoutes } from '../features/account/routes';
import { assetsRoutes } from '../features/assets/routes';
import { auditRoutes } from '../features/audit/routes';
import { RequireAuth } from '../features/auth/RequireAuth';
import { governanceRoutes } from '../features/governance/routes';
import { groupsRoutes } from '../features/groups/routes';
import { mcpRoutes } from '../features/mcp/routes';
import { overviewRoutes } from '../features/overview/routes';
import { usersRoutes } from '../features/users/routes';
import { usageRoutes } from '../features/usage/routes';
import { tenantsRoutes } from '../features/tenants/routes';
import { NotFoundPage } from '../shared/components/NotFoundPage';
import { HomeRedirect } from './HomeRedirect';
import { AdminLayout } from './layouts/AdminLayout';
import { ConsoleLayout } from './layouts/ConsoleLayout';

const appRoutes: RouteObject[] = [
  {
    path: '/',
    element: <RequireAuth />,
    children: [{ index: true, element: <HomeRedirect /> }],
  },
  {
    path: '/console',
    element: <RequireAuth />,
    children: [
      {
        element: <ConsoleLayout />,
        children: [
          {
            index: true,
            element: <Navigate to="models" replace />,
          },
          ...accountRoutes,
          {
            path: '*',
            element: <NotFoundPage />,
          },
        ],
      },
    ],
  },
  {
    path: '/admin',
    element: <RequireAuth />,
    children: [
      {
        element: <AdminLayout />,
        children: [
          {
            index: true,
            element: <Navigate to="overview" replace />,
          },
          overviewRoutes,
          usageRoutes,
          assetsRoutes,
          mcpRoutes,
          governanceRoutes,
          groupsRoutes,
          usersRoutes,
          tenantsRoutes,
          auditRoutes,
          {
            path: '*',
            element: <NotFoundPage />,
          },
        ],
      },
    ],
  },
  {
    path: '*',
    element: <NotFoundPage />,
  },
];

const router = createBrowserRouter(appRoutes);

export function AppRouter() {
  return <RouterProvider router={router} />;
}
