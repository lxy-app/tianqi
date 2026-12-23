import type { RouteObject } from 'react-router-dom';
import { AdminUsagePage } from './AdminUsagePage';

export const usageRoutes: RouteObject = {
  path: 'usage',
  element: <AdminUsagePage />,
};
