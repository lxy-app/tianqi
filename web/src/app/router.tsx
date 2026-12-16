import {
  Navigate,
  RouterProvider,
  createBrowserRouter,
} from 'react-router-dom';
import { assetsRoutes } from '../features/assets/routes';
import { auditRoutes } from '../features/audit/routes';
import { RequireAuth } from '../features/auth/RequireAuth';
import { overviewRoutes } from '../features/overview/routes';
import { usersRoutes } from '../features/users/routes';
import { NotFoundPage } from '../shared/components/NotFoundPage';
import { AdminLayout } from './layouts/AdminLayout';

const router = createBrowserRouter([
  {
    path: '/',
    element: <Navigate to="/admin/overview" replace />,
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
          assetsRoutes,
          usersRoutes,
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
]);

export function AppRouter() {
  return <RouterProvider router={router} />;
}
