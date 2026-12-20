import {
  AppstoreOutlined,
  ArrowLeftOutlined,
  KeyOutlined,
  LogoutOutlined,
  MoonOutlined,
  PieChartOutlined,
  SunOutlined,
} from '@ant-design/icons';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { App as AntdApp, Button, Layout, Menu, Space, Typography } from 'antd';
import { Outlet, useLocation, useNavigate } from 'react-router-dom';
import { logout } from '../../features/auth/api';
import { useSession } from '../../features/auth/session-context';
import { getErrorMessage } from '../../shared/api/errors';
import { redirectToLogin } from '../../shared/api/navigation';
import { BrandMark } from '../BrandMark';
import { useTheme } from '../theme-context';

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
  const { theme, toggleTheme } = useTheme();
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
          borderBottom: '1px solid var(--tq-border)',
          background: 'var(--tq-bg-container)',
          lineHeight: 'normal',
        }}
      >
        <div
          style={{
            display: 'flex',
            flex: '0 0 auto',
            alignItems: 'center',
            gap: 12,
          }}
        >
          <BrandMark />
          <div>
            <Typography.Title level={4} style={{ margin: 0 }}>
              用户控制台
            </Typography.Title>
            <Typography.Text type="secondary">
              {user.display_name || user.email}
            </Typography.Text>
          </div>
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
          <Button
            type="text"
            icon={theme === 'dark' ? <SunOutlined /> : <MoonOutlined />}
            aria-label={theme === 'dark' ? '切换到浅色主题' : '切换到暗黑主题'}
            title={theme === 'dark' ? '切换到浅色主题' : '切换到暗黑主题'}
            onClick={toggleTheme}
          />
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
