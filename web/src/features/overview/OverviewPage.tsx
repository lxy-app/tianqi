import { ReloadOutlined } from '@ant-design/icons';
import {
  Alert,
  Badge,
  Button,
  Card,
  Col,
  Descriptions,
  Row,
  Spin,
  Tag,
  Typography,
} from 'antd';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { useOverviewQuery } from './queries';

export function OverviewPage() {
  const { data, isPending, isError, error, refetch, isFetching } =
    useOverviewQuery();

  if (isPending) {
    return (
      <Card>
        <div className="overview-loading">
          <Spin size="large" />
        </div>
      </Card>
    );
  }

  if (isError) {
    return (
      <ApiErrorState
        title="无法加载运行概览"
        error={error}
        onRetry={() => void refetch()}
      />
    );
  }

  return (
    <div className="overview-page">
      <Row gutter={[16, 16]}>
        <Col xs={24} md={12}>
          <Card variant="borderless" className="overview-metric">
            <Typography.Text type="secondary">服务状态</Typography.Text>
            <div className="overview-metric__value">
              <Badge
                status={data.ready ? 'success' : 'error'}
                text={data.ready ? '服务已就绪' : '服务未就绪'}
              />
            </div>
            <Typography.Text type="secondary">
              状态来自网关实时就绪标记
            </Typography.Text>
          </Card>
        </Col>
        <Col xs={24} md={12}>
          <Card variant="borderless" className="overview-metric">
            <Typography.Text type="secondary">当前阶段</Typography.Text>
            <div className="overview-metric__value">Messages 调用闭环</div>
            <Typography.Text type="secondary">
              模型资产、本地快照与 Anthropic Messages 文本及工具调用转发已接入
            </Typography.Text>
          </Card>
        </Col>
      </Row>

      <Card
        title="服务信息"
        variant="borderless"
        extra={
          <Button
            icon={<ReloadOutlined />}
            loading={isFetching}
            onClick={() => void refetch()}
          >
            刷新
          </Button>
        }
      >
        <Descriptions
          column={{ xs: 1, sm: 2 }}
          items={[
            {
              key: 'service',
              label: '服务名称',
              children: data.service,
            },
            {
              key: 'version',
              label: '服务版本',
              children: <Tag>{data.version}</Tag>,
            },
            {
              key: 'status',
              label: '工程状态',
              children: <code>{data.status}</code>,
            },
            {
              key: 'api',
              label: '管理 API',
              children: <code>/api/admin/v1</code>,
            },
          ]}
        />
      </Card>

      <Alert
        type="info"
        showIcon
        title="Messages 数据面已接入"
        description="模型、Provider、Channel 和路由资产支持创建、编辑、禁用及快照校准；/v1/models 返回当前身份已授权的模型目录，/v1/messages 支持 Anthropic Messages 与 OpenAI Compatible 上游（后者自动转换为 Chat Completions 调用）的文本、用户 base64 图片与工具调用非流式与 SSE 调用，并执行用户组模型授权和按模型计价币种（CNY/USD）余额结算。URL 图片、Extended Thinking 与 Casbin 策略仍未开放。"
      />
    </div>
  );
}
