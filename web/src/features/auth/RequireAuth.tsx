import { Card, Spin } from 'antd';
import { Outlet } from 'react-router-dom';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { useSessionQuery } from './queries';
import { SessionContext } from './session-context';

export function RequireAuth() {
  const { data, isPending, isError, error, refetch } = useSessionQuery();

  if (isPending) {
    return (
      <Card className="session-loading" aria-label="正在验证登录状态">
        <Spin size="large" />
      </Card>
    );
  }

  if (isError) {
    return (
      <div className="session-error">
        <ApiErrorState
          title="无法验证登录状态"
          error={error}
          onRetry={() => void refetch()}
        />
      </div>
    );
  }

  return (
    <SessionContext.Provider value={data}>
      <Outlet />
    </SessionContext.Provider>
  );
}
