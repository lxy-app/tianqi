import { Alert, Button, Flex, Space, Spin, Tag, Typography } from 'antd';
import { getErrorMessage } from '../../shared/api/errors';
import { ROUTE_COVERAGE_PAGE_SIZE } from './api';
import { useRouteCoverageQuery } from './queries';
import {
  computeGroupRouteCoverage,
  isRoutePageIncomplete,
  routeDisplayName,
  type ModelRouteCoverage,
} from './routeCoverage';
import type { RouteScopeSummary } from './types';

interface GroupRouteCoverageProps {
  groupId: string;
  groupName: string;
  modelIds: readonly string[];
  resolveModelLabel: (modelId: string) => string;
  enabled?: boolean;
  tenantId?: string;
}

function formatPriority(priority: number | null | undefined) {
  return priority ?? '未设置';
}

function formatUngrantedRoute(
  route: RouteScopeSummary,
  resolveModelLabel: (modelId: string) => string,
) {
  const modelId = route.model_id ?? null;
  const modelText = modelId ? resolveModelLabel(modelId) : '未指定模型';
  const disabledText = route.status === 'disabled' ? '，Route 已禁用' : '';
  return `${routeDisplayName(route)}（模型：${modelText}，优先级 ${formatPriority(route.route_priority)}${disabledText}）`;
}

export function GroupRouteCoverage({
  groupId,
  groupName,
  modelIds,
  resolveModelLabel,
  enabled = true,
  tenantId,
}: GroupRouteCoverageProps) {
  const routesQuery = useRouteCoverageQuery(enabled, tenantId);

  if (!enabled) {
    return null;
  }

  let content;
  if (routesQuery.isPending) {
    content = (
      <Space size={6}>
        <Spin size="small" />
        <Typography.Text type="secondary">路由覆盖加载中…</Typography.Text>
      </Space>
    );
  } else if (routesQuery.isError) {
    content = (
      <Alert
        type="error"
        showIcon
        title="路由覆盖加载失败"
        description={getErrorMessage(routesQuery.error)}
        action={
          <Button
            size="small"
            onClick={() => {
              void routesQuery.refetch();
            }}
          >
            重试路由覆盖
          </Button>
        }
      />
    );
  } else {
    const data = routesQuery.data;
    const items = data.items;
    const incomplete = isRoutePageIncomplete(data);
    const summary = computeGroupRouteCoverage(
      groupId,
      modelIds,
      items,
      incomplete,
    );
    const modelText = (entry: ModelRouteCoverage) =>
      resolveModelLabel(entry.modelId);
    const groupText = summary.group.map(
      (entry) =>
        `${modelText(entry)} → ${entry.route ? routeDisplayName(entry.route) : ''}（优先级 ${formatPriority(entry.route?.route_priority)}）`,
    );
    const defaultText = summary.defaultRoutes.map(
      (entry) =>
        `${modelText(entry)}（${entry.route ? routeDisplayName(entry.route) : ''}）`,
    );

    content = (
      <>
        {incomplete ? (
          <Alert
            type="warning"
            showIcon
            title="路由结果不完整，覆盖结论仅供参考"
            description={`共 ${data.total} 条 Route，单页容量 ${data.page_size || ROUTE_COVERAGE_PAGE_SIZE} 条，当前仅加载第 1 页 ${items.length} 条。未加载部分可能仍有适用于该组的 Route，未命中项已标记为“待确认”，请前往资产页按模型或用户组筛选核实。`}
          />
        ) : null}

        {summary.isEmpty ? (
          <Typography.Text type="secondary">
            暂无模型授权，也未配置该组专属路由
          </Typography.Text>
        ) : (
          <>
            {summary.group.length > 0 ? (
              <Flex gap="small" align="baseline" wrap>
                <Tag color="blue">组专属 Route</Tag>
                <Typography.Text>{groupText.join('、')}</Typography.Text>
              </Flex>
            ) : null}
            {summary.defaultRoutes.length > 0 ? (
              <Flex gap="small" align="baseline" wrap>
                <Tag color="green">使用默认 Route</Tag>
                <Typography.Text>{defaultText.join('、')}</Typography.Text>
              </Flex>
            ) : null}
            {summary.uncovered.length > 0 ? (
              <Flex gap="small" align="baseline" wrap>
                <Tag color="orange">已授权但未覆盖</Tag>
                <Typography.Text type="warning">
                  {summary.uncovered.map(modelText).join('、')}
                </Typography.Text>
              </Flex>
            ) : null}
            {summary.pending.length > 0 ? (
              <Flex gap="small" align="baseline" wrap>
                <Tag>覆盖待确认</Tag>
                <Typography.Text type="secondary">
                  {summary.pending.map(modelText).join('、')}
                </Typography.Text>
              </Flex>
            ) : null}
          </>
        )}

        {summary.ungrantedRoutes.length > 0 ? (
          <Alert
            type="warning"
            showIcon
            title="已配置 Route 但缺少模型授权"
            description={`以下组 Route 绑定的模型不在该组当前模型授权中（有 Route 无授权），运行时暂不生效：${summary.ungrantedRoutes
              .map((route) => formatUngrantedRoute(route, resolveModelLabel))
              .join('；')}。请补充该组模型授权，或前往资产页调整 Route 作用域（此处不修改 Route）。`}
          />
        ) : null}
      </>
    );
  }

  return (
    <div
      aria-label={`${groupName} 路由覆盖`}
      style={{
        borderTop: '1px dashed rgba(0, 0, 0, 0.12)',
        paddingTop: 8,
      }}
    >
      <Space orientation="vertical" size={4} className="full-width">
        <Typography.Text strong>路由覆盖</Typography.Text>
        {content}
      </Space>
    </div>
  );
}
