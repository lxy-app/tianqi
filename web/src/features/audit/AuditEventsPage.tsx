import { useState } from 'react';
import { Button, Card, DatePicker, Form, Input, Table, Tag } from 'antd';
import type { TableProps } from 'antd';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import type { AuditEvent } from '../users/types';
import type { AuditEventsQuery } from './api';
import { useAuditEventsQuery } from './queries';

interface TimeRangeValue {
  toISOString: () => string;
}

interface AuditFilterValues {
  user_id?: string;
  actor_id?: string;
  range?: [TimeRangeValue | null, TimeRangeValue | null] | null;
}

const columns: TableProps<AuditEvent>['columns'] = [
  { title: '事件类型', dataIndex: 'event_type', key: 'event_type' },
  {
    title: '用户 ID',
    dataIndex: 'subject_user_id',
    key: 'subject_user_id',
    ellipsis: true,
  },
  {
    title: '操作者 ID',
    dataIndex: 'actor_user_id',
    key: 'actor_user_id',
    render: (value: string | null) => value || '—',
    ellipsis: true,
  },
  {
    title: '结果',
    dataIndex: 'result',
    key: 'result',
    render: (value: string) => (
      <Tag color={value === 'success' ? 'green' : 'red'}>{value}</Tag>
    ),
  },
  {
    title: '请求 ID',
    dataIndex: 'request_id',
    key: 'request_id',
    ellipsis: true,
  },
  {
    title: '发生时间',
    dataIndex: 'occurred_at',
    key: 'occurred_at',
    render: (value: string) => <DateTimeText value={value} />,
  },
];

export function AuditEventsPage() {
  const [form] = Form.useForm<AuditFilterValues>();
  const [query, setQuery] = useState<AuditEventsQuery>({
    page: 1,
    page_size: 20,
  });
  const { data, isPending, isError, error, isFetching, refetch } =
    useAuditEventsQuery(query);

  const applyFilters = (values: AuditFilterValues) => {
    const [from, to] = values.range ?? [];
    setQuery((current) => ({
      page: 1,
      page_size: current.page_size,
      user_id: values.user_id?.trim() || undefined,
      actor_id: values.actor_id?.trim() || undefined,
      from: from?.toISOString(),
      to: to?.toISOString(),
    }));
  };

  if (isPending) {
    return <Card loading title="审计查询" />;
  }

  if (isError) {
    return (
      <ApiErrorState
        title="无法加载审计事件"
        error={error}
        onRetry={() => void refetch()}
      />
    );
  }

  return (
    <Card title="审计查询">
      <Form<AuditFilterValues>
        form={form}
        layout="inline"
        onFinish={applyFilters}
        className="audit-filters"
      >
        <Form.Item name="user_id" label="用户 ID">
          <Input placeholder="被操作用户" allowClear />
        </Form.Item>
        <Form.Item name="actor_id" label="操作者 ID">
          <Input placeholder="操作发起者" allowClear />
        </Form.Item>
        <Form.Item name="range" label="发生时间">
          <DatePicker.RangePicker showTime allowClear />
        </Form.Item>
        <Form.Item>
          <Button type="primary" htmlType="submit">
            查询
          </Button>
        </Form.Item>
        <Form.Item>
          <Button
            onClick={() => {
              form.resetFields();
              setQuery((current) => ({
                page: 1,
                page_size: current.page_size,
              }));
            }}
          >
            重置
          </Button>
        </Form.Item>
      </Form>

      <Table<AuditEvent>
        rowKey="id"
        columns={columns}
        dataSource={data.items}
        loading={isFetching}
        scroll={{ x: 1100 }}
        locale={{ emptyText: '没有符合筛选条件的审计事件' }}
        pagination={{
          current: data.page,
          pageSize: data.page_size,
          total: data.total,
          showSizeChanger: true,
          showTotal: (total) => `共 ${total} 条审计事件`,
          onChange: (page, pageSize) => {
            setQuery((current) => ({
              ...current,
              page: pageSize === current.page_size ? page : 1,
              page_size: pageSize,
            }));
          },
        }}
        expandable={{
          expandedRowRender: (event) => (
            <pre className="audit-details">
              {event.details == null
                ? '无附加详情'
                : JSON.stringify(event.details, null, 2)}
            </pre>
          ),
          rowExpandable: (event) => event.details != null,
        }}
      />
    </Card>
  );
}
