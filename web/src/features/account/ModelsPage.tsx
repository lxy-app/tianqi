import { Alert, Card, Descriptions, Empty, Space, Typography } from 'antd';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { formatAmount } from '../../shared/money';
import { CopyButton } from './CopyButton';
import { buildMessagesCurl } from './modelsCurl';
import { useAccountModelsQuery } from './queries';
import type { AccountModel } from './types';

function formatBytes(value: number) {
  const units = ['B', 'KiB', 'MiB', 'GiB'];
  let size = value;
  let unit = 0;
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024;
    unit += 1;
  }
  return `${new Intl.NumberFormat('zh-CN', {
    maximumFractionDigits: 1,
  }).format(size)} ${units[unit]}`;
}

function ModelCard({ model }: { model: AccountModel }) {
  const curl = buildMessagesCurl(model.name, window.location.origin);
  return (
    <Card
      title={
        <Space wrap>
          <span>{model.display_name || model.name}</span>
          {model.display_name ? (
            <Typography.Text type="secondary">{model.name}</Typography.Text>
          ) : null}
        </Space>
      }
    >
      <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
        <Descriptions
          column={{ xs: 1, sm: 2 }}
          items={[
            {
              key: 'context',
              label: '上下文',
              children: `${model.max_context_tokens.toLocaleString('zh-CN')} Token`,
            },
            {
              key: 'request-size',
              label: '请求大小',
              children: `最大 ${formatBytes(model.max_request_bytes)}`,
            },
            {
              key: 'pricing-currency',
              label: '计价币种',
              children: model.pricing.currency,
            },
            {
              key: 'pricing-output',
              label: '输出单价（每百万 Token）',
              children: formatAmount(
                model.pricing.output_micros_per_million_tokens,
                model.pricing.currency,
              ),
            },
            {
              key: 'pricing-input',
              label: '输入单价（每百万 Token）',
              children: formatAmount(
                model.pricing.input_micros_per_million_tokens,
                model.pricing.currency,
              ),
            },
            {
              key: 'pricing-cache',
              label: '缓存单价（写入 / 读取，每百万 Token）',
              children: `${formatAmount(
                model.pricing.cache_creation_input_micros_per_million_tokens,
                model.pricing.currency,
              )} / ${formatAmount(
                model.pricing.cache_read_input_micros_per_million_tokens,
                model.pricing.currency,
              )}`,
            },
          ]}
        />
        <div>
          <Space style={{ marginBottom: 8 }} wrap>
            <strong>Anthropic Messages curl 示例</strong>
            <CopyButton
              text={curl}
              label={`复制 ${model.name} 的 curl 示例`}
              successMessage="curl 示例已复制"
            />
          </Space>
          <pre
            aria-label={`${model.name} 的 curl 示例`}
            style={{
              overflow: 'auto',
              margin: 0,
              padding: 16,
              borderRadius: 8,
              background: 'var(--tq-bg-subtle)',
              fontSize: 12,
            }}
          >
            {curl}
          </pre>
        </div>
      </Space>
    </Card>
  );
}

export function ModelsPage() {
  const { data, isPending, isError, error, refetch } = useAccountModelsQuery();

  if (isPending) {
    return <Card loading title="已授权模型" />;
  }

  if (isError) {
    return (
      <ApiErrorState
        title="无法加载已授权模型"
        error={error}
        onRetry={() => void refetch()}
      />
    );
  }

  return (
    <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
      <Alert
        type="info"
        showIcon
        title="已授权模型"
        description="这里展示当前账号获得授权的逻辑模型，不代表上游连通性或实际可调用性已经验证。调用仍受密钥状态、额度和运行期路由约束。"
      />
      {data.items.length === 0 ? (
        <Card>
          <Empty description="暂无已授权模型，请联系管理员配置用户组授权。" />
        </Card>
      ) : (
        data.items.map((model: AccountModel) => (
          <ModelCard key={model.name} model={model} />
        ))
      )}
    </Space>
  );
}
