import { Button, Result } from 'antd';
import { useNavigate } from 'react-router-dom';

interface ForbiddenPageProps {
  description?: string;
}

export function ForbiddenPage({
  description = '当前账号没有访问此管理功能的权限，请联系平台管理员。',
}: ForbiddenPageProps) {
  const navigate = useNavigate();

  return (
    <Result
      status="403"
      title="无权访问"
      subTitle={description}
      extra={
        <Button type="primary" onClick={() => navigate('/admin/overview')}>
          返回运行概览
        </Button>
      }
    />
  );
}
