import { Alert, Button, Result } from 'antd';
import { ApiError, getErrorMessage } from '../api/errors';
import { ForbiddenPage } from './ForbiddenPage';

interface ApiErrorStateProps {
  title: string;
  error: unknown;
  onRetry: () => void;
}

export function ApiErrorState({
  title,
  error,
  onRetry,
}: ApiErrorStateProps) {
  if (error instanceof ApiError && error.status === 403) {
    return <ForbiddenPage description={getErrorMessage(error)} />;
  }

  if (error instanceof ApiError && error.status === 401) {
    return (
      <Result
        status="403"
        title="登录状态已失效"
        subTitle="正在跳转登录页，请重新登录后返回当前页面。"
      />
    );
  }

  return (
    <Alert
      type="error"
      showIcon
      title={title}
      description={getErrorMessage(error)}
      action={
        <Button size="small" onClick={onRetry}>
          重试
        </Button>
      }
    />
  );
}
