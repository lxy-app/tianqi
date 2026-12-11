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
import { getErrorMessage } from '../../shared/api/errors';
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
      <Alert
        type="error"
        showIcon
        title="无法加载运行概览"
        description={getErrorMessage(error)}
        action={
          <Button size="small" onClick={() => void refetch()}>
            重试
          </Button>
        }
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
            <div className="overview-metric__value">工程基线</div>
            <Typography.Text type="secondary">
              尚未接入生产数据面与持久化存储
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
        title="当前为只读管理基线"
        description="资产、授权和审计能力将在对应后端接口与安全边界就绪后逐步接入。"
      />
    </div>
  );
}
