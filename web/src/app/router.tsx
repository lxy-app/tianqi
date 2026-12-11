import {
  Navigate,
  RouterProvider,
  createBrowserRouter,
} from 'react-router-dom';
import { overviewRoutes } from '../features/overview/routes';
import { NotFoundPage } from '../shared/components/NotFoundPage';
import { AdminLayout } from './layouts/AdminLayout';

const router = createBrowserRouter([
  {
    path: '/',
    element: <Navigate to="/admin/overview" replace />,
  },
  {
    path: '/admin',
    element: <AdminLayout />,
    children: [
      {
        index: true,
        element: <Navigate to="overview" replace />,
      },
      overviewRoutes,
      {
        path: '*',
        element: <NotFoundPage />,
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
