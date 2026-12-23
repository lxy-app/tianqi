import { Alert, Card, Space, Tabs, Typography } from 'antd';
import { useSearchParams } from 'react-router-dom';
import { useSession } from '../auth/session-context';
import { TenantScopeSelect } from '../tenant-scope/TenantScopeSelect';
import { useTenantScope } from '../tenant-scope/useTenantScope';
import { isMcpTab, mcpTabLabels } from './config';
import { PolicyTab } from './PolicyTab';
import { RestApisTab } from './RestApisTab';
import { ServicesTab } from './ServicesTab';
import { ToolsTab } from './ToolsTab';

export function McpPage() {
  const { user } = useSession();
  const canWrite = user.roles.includes('platform_admin');
  const [searchParams, setSearchParams] = useSearchParams();
  const scope = useTenantScope();
  const requestedTab = searchParams.get('tab');
  const activeTab = isMcpTab(requestedTab) ? requestedTab : 'rest';

  return (
    <div className="mcp-page">
      <Alert
        type="info"
        showIcon
        title="MCP 只读 MVP 管理"
        description="当前仅配置固定 GET Operation、不可变工具版本、服务 Release 和组级默认拒绝策略；上游凭证注入、写工具与审批/对账、执行记录查询尚未开放。"
      />
      {!canWrite ? (
        <Alert
          type="info"
          showIcon
          title="当前为只读视图"
          description="只有 platform_admin 可以创建、发布、禁用或启用；当前角色可查看 REST API、工具、服务与策略状态。"
        />
      ) : null}
      <Card
        title={
          <Space size={8} wrap>
            <span>MCP 网关</span>
            <Typography.Text type="secondary" code>/mcp/{'{service}'}</Typography.Text>
          </Space>
        }
      >
        <TenantScopeSelect style={{ marginBottom: 16 }} />
        <Tabs
          key={scope.scopeKey}
          activeKey={activeTab}
          onChange={(key) => {
            if (!isMcpTab(key)) return;
            const next = new URLSearchParams(searchParams);
            next.set('tab', key);
            setSearchParams(next, { replace: true });
          }}
          items={[
            {
              key: 'rest',
              label: mcpTabLabels.rest,
              children: (
                <RestApisTab canWrite={canWrite} tenantId={scope.tenantId} />
              ),
            },
            {
              key: 'tools',
              label: mcpTabLabels.tools,
              children: (
                <ToolsTab canWrite={canWrite} tenantId={scope.tenantId} />
              ),
            },
            {
              key: 'services',
              label: mcpTabLabels.services,
              children: (
                <ServicesTab canWrite={canWrite} tenantId={scope.tenantId} />
              ),
            },
            {
              key: 'policy',
              label: mcpTabLabels.policy,
              children: (
                <PolicyTab canWrite={canWrite} tenantId={scope.tenantId} />
              ),
            },
          ]}
        />
      </Card>
    </div>
  );
}
