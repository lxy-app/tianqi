import { Outlet } from 'react-router-dom';
import { ForbiddenPage } from '../../shared/components/ForbiddenPage';
import { useSession } from '../auth/session-context';

/**
 * Route-level platform_admin guard: non-admin sessions never mount child route
 * components, so tenant/policy/binding queries are never issued for them.
 */
export function RequirePlatformAdmin() {
  const { user } = useSession();
  if (!user.roles.includes('platform_admin')) {
    return (
      <ForbiddenPage description="租户管理仅向 platform_admin 开放；当前角色不会发起租户、策略或身份绑定请求。" />
    );
  }
  return <Outlet />;
}
