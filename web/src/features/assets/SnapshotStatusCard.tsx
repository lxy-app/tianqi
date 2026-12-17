import { ReloadOutlined } from '@ant-design/icons';
import {
  Alert,
  Badge,
  Button,
  Card,
  Descriptions,
  Tag,
  Typography,
} from 'antd';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { useAssetSnapshotQuery } from './queries';
import type { SnapshotFailure, SnapshotHealth } from './types';

const healthPresentation: Record<
  SnapshotHealth,
  {
    badge: 'success' | 'warning' | 'error';
    color: 'green' | 'gold' | 'red';
    label: string;
  }
> = {
  ready: { badge: 'success', color: 'green', label: '就绪' },
  stale: { badge: 'warning', color: 'gold', label: '已陈旧' },
  unavailable: { badge: 'error', color: 'red', label: '不可用' },
};

const failureLabels: Record<SnapshotFailure, string> = {
  load: 'load（快照加载失败）',
  validation: 'validation（完整校验失败）',
  target: 'target（目标校验失败）',
};

export function SnapshotStatusCard() {
  const { data, isPending, isError, error, isFetching, refetch } =
    useAssetSnapshotQuery();

  if (isPending) {
    return (
      <Card loading title="当前实例资产快照">
        <p>正在加载当前实例快照状态。</p>
      </Card>
    );
  }

  if (isError) {
    return (
      <Card title="当前实例资产快照">
        <ApiErrorState
          title="无法加载当前实例快照"
          error={error}
          onRetry={() => void refetch()}
        />
      </Card>
    );
  }

  const health = healthPresentation[data.health];

  return (
    <Card
      title="当前实例资产快照"
      extra={
        <Button
          aria-label="刷新快照状态"
          icon={<ReloadOutlined />}
          loading={isFetching}
          onClick={() => void refetch()}
        >
          刷新
        </Button>
      }
    >
      <Typography.Paragraph type="secondary">
        以下状态仅来自处理本次请求的当前实例，不代表其他节点或多节点聚合状态。
      </Typography.Paragraph>

      {data.health === 'stale' && (
        <Alert
          type="warning"
          showIcon
          title="警告：当前实例快照已陈旧"
          description="最近成功对账已超过配置的最大陈旧阈值，当前实例会按失败关闭策略拒绝依赖快照的数据面解析与就绪检查。请检查对账和存储状态。"
        />
      )}
      {data.health === 'unavailable' && (
        <Alert
          type="error"
          showIcon
          title="警告：当前实例快照不可用"
          description="当前实例没有可用的资产快照，数据面解析与就绪检查会失败关闭。请结合 last_failure 检查快照加载、完整校验或目标校验。"
        />
      )}

      <Descriptions
        column={{ xs: 1, sm: 2, lg: 3 }}
        items={[
          {
            key: 'version',
            label: '当前实例修订号',
            children: data.revision == null ? '—' : <Tag>{data.revision}</Tag>,
          },
          {
            key: 'health',
            label: '健康状态',
            children: (
              <Badge
                status={health.badge}
                text={
                  <Tag color={health.color}>
                    {health.label}（{data.health}）
                  </Tag>
                }
              />
            ),
          },
          {
            key: 'refreshed-at',
            label: '最近成功对账时间',
            children: <DateTimeText value={data.refreshed_at} />,
          },
          {
            key: 'max-staleness',
            label: '最大陈旧秒数',
            children: `${data.max_staleness_seconds} 秒`,
          },
          {
            key: 'last-failure',
            label: 'last_failure',
            children: data.last_failure
              ? failureLabels[data.last_failure]
              : '无',
          },
        ]}
      />
    </Card>
  );
}
