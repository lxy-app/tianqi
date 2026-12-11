import { DashboardOutlined } from '@ant-design/icons';
import { Layout, Menu, Tag, Typography } from 'antd';
import type { MenuProps } from 'antd';
import { Outlet, useLocation, useNavigate } from 'react-router-dom';

const navigationItems: MenuProps['items'] = [
  {
    key: '/admin/overview',
    icon: <DashboardOutlined />,
    label: '运行概览',
  },
];

export function AdminLayout() {
  const location = useLocation();
  const navigate = useNavigate();
  const overviewSelected = location.pathname.startsWith('/admin/overview');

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
          selectedKeys={overviewSelected ? ['/admin/overview'] : []}
          onClick={({ key }) => navigate(key)}
        />
      </Layout.Sider>

      <Layout>
        <Layout.Header className="admin-header">
          <div>
            <Typography.Text className="admin-header__eyebrow">
              TIANQU AI GATEWAY
            </Typography.Text>
            <Typography.Title level={4}>
              {overviewSelected ? '运行概览' : '页面未找到'}
            </Typography.Title>
          </div>
          <Tag color="blue">工程基线</Tag>
        </Layout.Header>

        <Layout.Content className="admin-content">
          <Outlet />
        </Layout.Content>
      </Layout>
    </Layout>
  );
}
