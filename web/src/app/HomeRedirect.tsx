import { Navigate } from 'react-router-dom';
import { useSession } from '../features/auth/session-context';

export function HomeRedirect() {
  const { user } = useSession();
  return (
    <Navigate
      to={user.roles.length > 0 ? '/admin/overview' : '/console/models'}
      replace
    />
  );
}
