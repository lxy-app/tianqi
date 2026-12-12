import {
  AuditOutlined,
  DashboardOutlined,
  LogoutOutlined,
  UserOutlined,
} from '@ant-design/icons';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { App as AntdApp, Button, Layout, Menu, Typography } from 'antd';
import type { MenuProps } from 'antd';
import { Outlet, useLocation, useNavigate } from 'react-router-dom';
import { logout } from '../../features/auth/api';
import { useSession } from '../../features/auth/session-context';
import { getErrorMessage } from '../../shared/api/errors';
import { redirectToLogin } from '../../shared/api/navigation';

const navigationItems: MenuProps['items'] = [
  {
    key: '/admin/overview',
    icon: <DashboardOutlined />,
    label: '运行概览',
  },
  {
    key: '/admin/users',
    icon: <UserOutlined />,
    label: '用户管理',
  },
  {
    key: '/admin/audit-events',
    icon: <AuditOutlined />,
    label: '审计查询',
  },
];

export function AdminLayout() {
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
    ['/admin/overview', '/admin/users', '/admin/audit-events'].find((path) =>
      location.pathname.startsWith(path),
    ) ?? '';
  const pageTitle =
    selectedKey === '/admin/users'
      ? location.pathname === '/admin/users'
        ? '用户管理'
        : '用户详情'
      : selectedKey === '/admin/audit-events'
        ? '审计查询'
        : selectedKey === '/admin/overview'
          ? '运行概览'
          : '页面未找到';

  return (
    <Layout className="admin-shell">
      <Layout.Sider
        breakpoint="lg"
        collapsedWidth="0"
        width={224}
        theme="light"
        className="admin-sider"
      >
        <div className="admin-brand" aria-label="天衢 AI 网关">
          <span className="admin-brand__mark">天</span>
          <span className="admin-brand__text">
            <strong>天衢 AI 网关</strong>
            <small>管理控制面</small>
          </span>
        </div>
        <Menu
          mode="inline"
          items={navigationItems}
          selectedKeys={selectedKey ? [selectedKey] : []}
          onClick={({ key }) => navigate(key)}
        />
      </Layout.Sider>

      <Layout>
        <Layout.Header className="admin-header">
          <div>
            <Typography.Text className="admin-header__eyebrow">
              TIANQU AI GATEWAY
            </Typography.Text>
            <Typography.Title level={4}>{pageTitle}</Typography.Title>
          </div>
          <div className="admin-header__account">
            <div className="admin-header__user">
              <Typography.Text strong>
                {user.display_name || user.email}
              </Typography.Text>
              <Typography.Text type="secondary">{user.email}</Typography.Text>
            </div>
            <Button
              icon={<LogoutOutlined />}
              loading={logoutMutation.isPending}
              onClick={() => logoutMutation.mutate()}
            >
              登出
            </Button>
          </div>
        </Layout.Header>

        <Layout.Content className="admin-content">
          <Outlet />
        </Layout.Content>
      </Layout>
    </Layout>
  );
}
