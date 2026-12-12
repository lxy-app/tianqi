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
            <div className="overview-metric__value">身份管理基线</div>
            <Typography.Text type="secondary">
              已接入 PostgreSQL；生产数据面尚未开放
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
        title="当前为身份与用户管理基线"
        description="Dex OIDC、用户角色/状态和审计已接入；资产与 Casbin 业务授权将在后续安全边界就绪后接入。"
      />
    </div>
  );
}
