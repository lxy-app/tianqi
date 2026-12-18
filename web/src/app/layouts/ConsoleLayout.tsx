import {
  AppstoreOutlined,
  ArrowLeftOutlined,
  KeyOutlined,
  LogoutOutlined,
  PieChartOutlined,
} from '@ant-design/icons';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { App as AntdApp, Button, Layout, Menu, Space, Typography } from 'antd';
import { Outlet, useLocation, useNavigate } from 'react-router-dom';
import { logout } from '../../features/auth/api';
import { useSession } from '../../features/auth/session-context';
import { getErrorMessage } from '../../shared/api/errors';
import { redirectToLogin } from '../../shared/api/navigation';

const navigationItems = [
  {
    key: '/console/models',
    icon: <AppstoreOutlined />,
    label: '我的模型',
  },
  {
    key: '/console/api-keys',
    icon: <KeyOutlined />,
    label: '访问密钥',
  },
  {
    key: '/console/usage',
    icon: <PieChartOutlined />,
    label: '额度与用量',
  },
];

export function ConsoleLayout() {
  const location = useLocation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const { message } = AntdApp.useApp();
  const { user } = useSession();
  const logoutMutation = useMutation({
    mutationFn: logout,
    onSuccess: () => {
      queryClient.clear();
      redirectToLogin();
    },
    onError: (error) => {
      void message.error(`登出失败：${getErrorMessage(error)}`);
    },
  });
  const selectedKey =
    navigationItems.find((item) => location.pathname.startsWith(item.key))
      ?.key ?? '';

  return (
    <Layout style={{ minHeight: '100vh' }}>
      <Layout.Header
        style={{
          display: 'flex',
          flexWrap: 'wrap',
          alignItems: 'center',
          gap: 16,
          height: 'auto',
          minHeight: 72,
          padding: '12px 24px',
          borderBottom: '1px solid #edf0f5',
          background: '#fff',
          lineHeight: 'normal',
        }}
      >
        <div style={{ flex: '0 0 auto' }}>
          <Typography.Title level={4} style={{ margin: 0 }}>
            用户控制台
          </Typography.Title>
          <Typography.Text type="secondary">
            {user.display_name || user.email}
          </Typography.Text>
        </div>
        <Menu
          aria-label="用户控制台导航"
          mode="horizontal"
          items={navigationItems.map((item) => ({
            ...item,
            'aria-label': item.label,
            'aria-current':
              item.key === selectedKey ? ('page' as const) : undefined,
          }))}
          selectedKeys={selectedKey ? [selectedKey] : []}
          onClick={({ key }) => navigate(key)}
          style={{ flex: '1 1 360px', minWidth: 0, borderBottom: 'none' }}
        />
        <Space wrap>
          {user.roles.length > 0 ? (
            <Button
              icon={<ArrowLeftOutlined />}
              aria-label="返回管理后台"
              onClick={() => navigate('/admin/overview')}
            >
              返回管理后台
            </Button>
          ) : null}
          <Button
            icon={<LogoutOutlined />}
            aria-label="登出"
            loading={logoutMutation.isPending}
            onClick={() => logoutMutation.mutate()}
          >
            登出
          </Button>
        </Space>
      </Layout.Header>
      <Layout.Content
        style={{
          width: '100%',
          maxWidth: 1440,
          margin: '0 auto',
          padding: 24,
        }}
      >
        <Outlet />
      </Layout.Content>
    </Layout>
  );
}
