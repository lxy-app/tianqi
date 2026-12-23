import {
  AppstoreOutlined,
  ArrowLeftOutlined,
  DownOutlined,
  KeyOutlined,
  LoadingOutlined,
  LogoutOutlined,
  MoonOutlined,
  PieChartOutlined,
  SunOutlined,
  UserOutlined,
} from '@ant-design/icons';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  App as AntdApp,
  Avatar,
  Button,
  Dropdown,
  Layout,
  Menu,
  Typography,
} from 'antd';
import type { MenuProps } from 'antd';
import { useEffect } from 'react';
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
  useEffect(() => {
    document.documentElement.scrollTop = 0;
    document.body.scrollTop = 0;
  }, [location.pathname]);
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
  const userEmail = user.email ?? '';
  const displayName = user.display_name || userEmail || '当前用户';
  const canOpenAdmin = user.roles.length > 0;
  const accountMenuItems: MenuProps['items'] = [
    ...(canOpenAdmin
      ? [
          {
            key: 'admin',
            icon: <ArrowLeftOutlined aria-hidden="true" />,
            label: '返回管理后台',
          },
          { key: 'account-divider', type: 'divider' as const },
        ]
      : []),
    {
      key: 'logout',
      icon: logoutMutation.isPending ? (
        <LoadingOutlined aria-hidden="true" />
      ) : (
        <LogoutOutlined aria-hidden="true" />
      ),
      label: logoutMutation.isPending ? '正在退出登录…' : '退出登录',
      danger: true,
      disabled: logoutMutation.isPending,
    },
  ];

  return (
    <Layout className="console-shell">
      <Layout.Header className="console-header">
        <div className="console-brand" aria-label="天启 AI 网关用户控制台">
          <BrandMark className="console-brand__mark" size={36} />
          <div className="console-brand__text">
            <Typography.Title level={4} className="console-brand__title">
              天启 AI 网关
            </Typography.Title>
            <Typography.Text type="secondary">用户控制台</Typography.Text>
          </div>
        </div>
        <Menu
          aria-label="用户控制台导航"
          className="console-header__navigation"
          mode="horizontal"
          disabledOverflow
          items={navigationItems.map((item) => ({
            ...item,
            'aria-label': item.label,
            'aria-current':
              item.key === selectedKey ? ('page' as const) : undefined,
          }))}
          selectedKeys={selectedKey ? [selectedKey] : []}
          onClick={({ key }) => navigate(key)}
        />
        <div className="console-header__actions">
          <Button
            type="text"
            className="console-header__icon-button"
            icon={theme === 'dark' ? <SunOutlined /> : <MoonOutlined />}
            aria-label={theme === 'dark' ? '切换到浅色主题' : '切换到暗黑主题'}
            title={theme === 'dark' ? '切换到浅色主题' : '切换到暗黑主题'}
            onClick={toggleTheme}
          />
          <Dropdown
            menu={{
              items: accountMenuItems,
              onClick: ({ key }) => {
                if (key === 'admin') navigate('/admin/overview');
                if (key === 'logout') logoutMutation.mutate();
              },
            }}
            trigger={['click']}
            placement="bottomRight"
            autoFocus
            destroyOnHidden
            disabled={logoutMutation.isPending}
          >
            <button
              type="button"
              className="console-header__identity"
              aria-label="当前用户菜单"
              aria-busy={logoutMutation.isPending}
              aria-haspopup="menu"
              disabled={logoutMutation.isPending}
            >
              <Avatar
                className="console-header__avatar"
                size={32}
                icon={<UserOutlined />}
              />
              <span className="console-header__user">
                <Typography.Text strong title={displayName}>
                  {displayName}
                </Typography.Text>
                {userEmail ? (
                  <Typography.Text
                    className="console-header__user-email"
                    type="secondary"
                    title={userEmail}
                  >
                    {userEmail}
                  </Typography.Text>
                ) : null}
              </span>
              {logoutMutation.isPending ? (
                <LoadingOutlined className="console-header__account-caret" />
              ) : (
                <DownOutlined className="console-header__account-caret" />
              )}
            </button>
          </Dropdown>
        </div>
      </Layout.Header>
      <Layout.Content className="console-content">
        <Outlet />
      </Layout.Content>
    </Layout>
  );
}
