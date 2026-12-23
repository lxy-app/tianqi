import {
  ApiOutlined,
  AppstoreOutlined,
  ApartmentOutlined,
  AuditOutlined,
  BranchesOutlined,
  ClusterOutlined,
  DashboardOutlined,
  DeploymentUnitOutlined,
  DownOutlined,
  FundOutlined,
  LoadingOutlined,
  LogoutOutlined,
  MenuOutlined,
  MoonOutlined,
  SafetyCertificateOutlined,
  SunOutlined,
  TeamOutlined,
  UserSwitchOutlined,
  UserOutlined,
} from '@ant-design/icons';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  App as AntdApp,
  Avatar,
  Button,
  Dropdown,
  Drawer,
  Grid,
  Layout,
  Menu,
  Typography,
} from 'antd';
import { useEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { Navigate, Outlet, useLocation, useNavigate } from 'react-router-dom';
import { logout } from '../../features/auth/api';
import { useSession } from '../../features/auth/session-context';
import { getErrorMessage } from '../../shared/api/errors';
import { redirectToLogin } from '../../shared/api/navigation';
import { BrandMark } from '../BrandMark';
import { useTheme } from '../theme-context';

const sidebarStorageKey = 'tianqi.admin.sidebar.collapsed';
const legacySidebarStorageKey = 'tianqu.admin.sidebar.collapsed';

const siderHandleIcon = (
  <svg
    className="admin-sider-handle__icon"
    width="12"
    height="12"
    viewBox="0 0 12 12"
    fill="none"
    aria-hidden="true"
    focusable="false"
  >
    <path
      d="M8 2 4.1 6 8 10"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
    />
  </svg>
);

const assetTabLabels = {
  model: '模型',
  provider: '模型供应商',
  channel: '渠道',
  route: '路由策略',
} as const;

type AssetTab = keyof typeof assetTabLabels;

const assetTabs = Object.keys(assetTabLabels) as AssetTab[];

function isAssetTab(value: string | null): value is AssetTab {
  return value !== null && assetTabs.includes(value as AssetTab);
}

function assetTabKey(tab: AssetTab) {
  return `/admin/assets?tab=${tab}`;
}

function selectedAssetTab(pathname: string, search: string): AssetTab {
  const detailKind =
    /^\/admin\/assets\/(model|provider|channel|route)\//.exec(pathname)?.[1];
  if (isAssetTab(detailKind ?? null)) return detailKind as AssetTab;
  const tab = new URLSearchParams(search).get('tab');
  return isAssetTab(tab) ? tab : 'model';
}

interface NavigationItem {
  key: string;
  icon: ReactNode;
  label: string;
}

const navigationItems: NavigationItem[] = [
  {
    key: '/admin/overview',
    icon: <DashboardOutlined />,
    label: '运行概览',
  },
  {
    key: '/admin/usage',
    icon: <FundOutlined />,
    label: '用量分析',
  },
  {
    key: assetTabKey('model'),
    icon: <AppstoreOutlined />,
    label: assetTabLabels.model,
  },
  {
    key: assetTabKey('provider'),
    icon: <ApiOutlined />,
    label: assetTabLabels.provider,
  },
  {
    key: assetTabKey('channel'),
    icon: <ClusterOutlined />,
    label: assetTabLabels.channel,
  },
  {
    key: assetTabKey('route'),
    icon: <BranchesOutlined />,
    label: assetTabLabels.route,
  },
  {
    key: '/admin/mcp',
    icon: <DeploymentUnitOutlined />,
    label: 'MCP 网关',
  },
  {
    key: '/admin/groups',
    icon: <TeamOutlined />,
    label: '分组管理',
  },
  {
    key: '/admin/access',
    icon: <SafetyCertificateOutlined />,
    label: '访问治理',
  },
  {
    key: '/admin/users',
    icon: <UserOutlined />,
    label: '用户管理',
  },
  {
    key: '/admin/tenants',
    icon: <ApartmentOutlined />,
    label: '租户管理',
  },
  {
    key: '/admin/audit-events',
    icon: <AuditOutlined />,
    label: '审计查询',
  },
];

const navigationGroups = [
  {
    key: 'group-run',
    label: '运行观测',
    itemKeys: ['/admin/overview', '/admin/usage'],
  },
  {
    key: 'group-models',
    label: '模型接入',
    itemKeys: [
      assetTabKey('model'),
      assetTabKey('provider'),
      assetTabKey('channel'),
      assetTabKey('route'),
    ],
  },
  {
    key: 'group-mcp',
    label: 'MCP 接入',
    itemKeys: ['/admin/mcp'],
  },
  {
    key: 'group-system',
    label: '系统管理',
    itemKeys: [
      '/admin/groups',
      '/admin/access',
      '/admin/users',
      '/admin/tenants',
      '/admin/audit-events',
    ],
  },
].map((group) => ({
  key: group.key,
  label: group.label,
  items: group.itemKeys.flatMap((key) => {
    const item = navigationItems.find((entry) => entry.key === key);
    return item ? [item] : [];
  }),
}));

function readDesktopCollapsed() {
  try {
    const stored = window.localStorage.getItem(sidebarStorageKey);
    if (stored !== null) return stored === 'true';
    const legacy = window.localStorage.getItem(legacySidebarStorageKey);
    if (legacy !== null) {
      try {
        window.localStorage.setItem(sidebarStorageKey, legacy);
        window.localStorage.removeItem(legacySidebarStorageKey);
      } catch {
        // The legacy value remains readable when storage migration is unavailable.
      }
    }
    return legacy === 'true';
  } catch {
    return false;
  }
}

function saveDesktopCollapsed(collapsed: boolean) {
  try {
    window.localStorage.setItem(sidebarStorageKey, String(collapsed));
    window.localStorage.removeItem(legacySidebarStorageKey);
  } catch {
    // Storage is optional; the in-memory preference still works.
  }
}

function AdminBrand() {
  return (
    <div className="admin-brand" aria-label="天启 AI 网关">
      <BrandMark className="admin-brand__mark" />
      <span className="admin-brand__text">
        <strong>天启 AI 网关</strong>
        <small>管理控制面</small>
      </span>
    </div>
  );
}

interface AdminNavigationProps {
  selectedKey: string;
  canManageAccess: boolean;
  canManageGroups: boolean;
  canViewUsage: boolean;
  onNavigate: (key: string) => void;
}

function AdminNavigation({
  selectedKey,
  canManageAccess,
  canManageGroups,
  canViewUsage,
  onNavigate,
}: AdminNavigationProps) {
  const items = navigationGroups.map((group) => ({
    type: 'group' as const,
    key: group.key,
    label: group.label,
    children: group.items
      .filter(
        (item) =>
          ((item.key !== '/admin/access' && item.key !== '/admin/tenants') ||
            canManageAccess) &&
          (item.key !== '/admin/groups' || canManageGroups) &&
          (item.key !== '/admin/usage' || canViewUsage),
      )
      .map((item) => ({
        ...item,
        'aria-label': item.label,
        'aria-current': item.key === selectedKey ? ('page' as const) : undefined,
      })),
  }));

  return (
    <Menu
      aria-label="管理导航"
      mode="inline"
      items={items}
      selectedKeys={selectedKey ? [selectedKey] : []}
      onClick={({ key }) => onNavigate(key)}
    />
  );
}

export function AdminLayout() {
  const location = useLocation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const { message } = AntdApp.useApp();
  const { user } = useSession();
  const { theme, toggleTheme } = useTheme();
  const screens = Grid.useBreakpoint();
  const isDesktop = screens.lg === true;
  const contentRef = useRef<HTMLElement>(null);
  const mobileNavRef = useRef<HTMLDivElement>(null);
  const [desktopCollapsed, setDesktopCollapsed] = useState(
    readDesktopCollapsed,
  );
  const [mobileNavState, setMobileNavState] = useState({
    open: false,
    pathname: location.pathname,
    isDesktop,
  });
  if (
    mobileNavState.pathname !== location.pathname ||
    mobileNavState.isDesktop !== isDesktop
  ) {
    // Route and breakpoint changes invalidate only temporary mobile navigation.
    setMobileNavState({ open: false, pathname: location.pathname, isDesktop });
  }
  const mobileNavOpen = mobileNavState.open && !isDesktop;
  const updateMobileNavOpen = (open: boolean) => {
    setMobileNavState({ open, pathname: location.pathname, isDesktop });
  };
  useEffect(() => {
    if (contentRef.current) contentRef.current.scrollTop = 0;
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

  if (user.roles.length === 0) {
    return <Navigate to="/console/models" replace />;
  }

  const isAssetPath = location.pathname.startsWith('/admin/assets');
  const activeAssetTab = selectedAssetTab(
    location.pathname,
    location.search,
  );
  const selectedKey = isAssetPath
    ? assetTabKey(activeAssetTab)
    : ([
        '/admin/overview',
        '/admin/usage',
        '/admin/mcp',
        '/admin/groups',
        '/admin/access',
        '/admin/users',
        '/admin/tenants',
        '/admin/audit-events',
      ].find((path) => location.pathname.startsWith(path)) ?? '');
  const pageTitle = isAssetPath
    ? location.pathname === '/admin/assets'
      ? assetTabLabels[activeAssetTab]
      : '资产详情'
    : selectedKey === '/admin/groups'
      ? location.pathname === '/admin/groups'
        ? '分组管理'
        : '分组详情'
      : selectedKey === '/admin/access'
      ? '访问治理'
      : selectedKey === '/admin/users'
      ? location.pathname === '/admin/users'
        ? '用户管理'
        : '用户详情'
      : selectedKey === '/admin/tenants'
        ? location.pathname === '/admin/tenants'
          ? '租户管理'
          : '租户详情'
      : selectedKey === '/admin/audit-events'
        ? '审计查询'
        : selectedKey === '/admin/mcp'
          ? 'MCP 网关'
        : selectedKey === '/admin/usage'
          ? '用量分析'
        : selectedKey === '/admin/overview'
          ? '运行概览'
          : '页面未找到';

  const toggleDesktopNavigation = () => {
    const collapsed = !desktopCollapsed;
    setDesktopCollapsed(collapsed);
    saveDesktopCollapsed(collapsed);
  };

  return (
    <Layout className="admin-shell">
      {isDesktop && (
        <div className="admin-sider-rail">
          <Layout.Sider
            id="admin-desktop-navigation"
            aria-label="桌面导航"
            collapsible
            collapsed={desktopCollapsed}
            collapsedWidth={64}
            trigger={null}
            width={224}
            theme="light"
            className="admin-sider"
          >
            <AdminBrand />
            <AdminNavigation
              selectedKey={selectedKey}
              canManageAccess={user.roles.includes('platform_admin')}
              canManageGroups={user.roles.includes('platform_admin')}
              canViewUsage={user.roles.some((role) => role === 'platform_admin' || role === 'auditor')}
              onNavigate={navigate}
            />
          </Layout.Sider>
          <button
            type="button"
            className="admin-sider-handle"
            aria-label={desktopCollapsed ? '展开侧边栏' : '收起侧边栏'}
            aria-expanded={!desktopCollapsed}
            aria-controls="admin-desktop-navigation"
            onClick={toggleDesktopNavigation}
          >
            {siderHandleIcon}
          </button>
        </div>
      )}

      <Layout className="admin-main">
        <Layout.Header className="admin-header">
          <div className="admin-header__leading">
            {!isDesktop && (
              <Button
                type="text"
                className="admin-nav-toggle"
                icon={<MenuOutlined />}
                aria-label={mobileNavOpen ? '关闭导航菜单' : '打开导航菜单'}
                aria-expanded={mobileNavOpen}
                aria-controls="admin-mobile-navigation"
                onClick={() => updateMobileNavOpen(!mobileNavOpen)}
              />
            )}
            <div className="admin-header__title">
              <Typography.Text className="admin-header__eyebrow">
                TIANQI AI GATEWAY
              </Typography.Text>
              <Typography.Title level={4}>{pageTitle}</Typography.Title>
            </div>
          </div>
          <div className="admin-header__account">
            <Button
              type="text"
              icon={theme === 'dark' ? <SunOutlined /> : <MoonOutlined />}
              aria-label={
                theme === 'dark' ? '切换到浅色主题' : '切换到暗黑主题'
              }
              title={theme === 'dark' ? '切换到浅色主题' : '切换到暗黑主题'}
              onClick={toggleTheme}
            />
            <Dropdown
              menu={{
                items: [
                  {
                    key: 'console',
                    icon: <UserSwitchOutlined aria-hidden="true" />,
                    label: '用户控制台',
                  },
                  { key: 'account-divider', type: 'divider' },
                  {
                    key: 'logout',
                    icon: logoutMutation.isPending ? (
                      <LoadingOutlined aria-hidden="true" />
                    ) : (
                      <LogoutOutlined aria-hidden="true" />
                    ),
                    label: logoutMutation.isPending
                      ? '正在退出登录…'
                      : '退出登录',
                    danger: true,
                    disabled: logoutMutation.isPending,
                  },
                ],
                onClick: ({ key }) => {
                  if (key === 'console') navigate('/console/models');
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
                className="admin-header__identity"
                aria-label="当前用户菜单"
                aria-busy={logoutMutation.isPending}
                aria-haspopup="menu"
                disabled={logoutMutation.isPending}
              >
                <Avatar
                  className="admin-header__avatar"
                  size={32}
                  icon={<UserOutlined />}
                />
                <span className="admin-header__user">
                  <Typography.Text
                    strong
                    title={user.display_name || user.email || '当前用户'}
                  >
                    {user.display_name || user.email || '当前用户'}
                  </Typography.Text>
                  {user.email ? (
                    <Typography.Text type="secondary" title={user.email}>
                      {user.email}
                    </Typography.Text>
                  ) : null}
                </span>
                {logoutMutation.isPending ? (
                  <LoadingOutlined className="admin-header__account-caret" />
                ) : (
                  <DownOutlined className="admin-header__account-caret" />
                )}
              </button>
            </Dropdown>
          </div>
        </Layout.Header>

        <Layout.Content
          ref={contentRef}
          className="admin-content"
          aria-label="页面内容"
          tabIndex={isDesktop ? 0 : undefined}
        >
          <div className="admin-content__inner">
            <Outlet />
          </div>
        </Layout.Content>
      </Layout>

      {!isDesktop && (
        <Drawer
          id="admin-mobile-navigation"
          rootClassName="admin-mobile-navigation-root"
          className="admin-mobile-drawer"
          title="导航菜单"
          placement="left"
          size={224}
          open={mobileNavOpen}
          onClose={() => updateMobileNavOpen(false)}
          closable={{ 'aria-label': '关闭导航菜单' }}
          keyboard
          autoFocus={false}
          focusable={{ focusTriggerAfterClose: true }}
          panelRef={mobileNavRef}
          afterOpenChange={(open) => {
            if (open) {
              mobileNavRef.current
                ?.querySelector<HTMLElement>(
                  '.ant-menu-item-selected, .ant-menu-item',
                )
                ?.focus({ preventScroll: true });
            }
          }}
          destroyOnHidden
        >
          <AdminBrand />
          <AdminNavigation
            selectedKey={selectedKey}
            canManageAccess={user.roles.includes('platform_admin')}
            canManageGroups={user.roles.includes('platform_admin')}
            canViewUsage={user.roles.some((role) => role === 'platform_admin' || role === 'auditor')}
            onNavigate={(key) => {
              updateMobileNavOpen(false);
              navigate(key);
            }}
          />
        </Drawer>
      )}
    </Layout>
  );
}
