import { useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Card,
  Flex,
  Modal,
  Space,
  Switch,
  Tag,
  Typography,
} from 'antd';
import { getErrorMessage } from '../../shared/api/errors';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { apiKeyPolicyRule } from '../governance/policy';
import { isUnknownOutcomeError, setTenantApiKeyPolicy } from './api';
import {
  applyTenantPolicyToCaches,
  useTenantApiKeyPolicyQuery,
} from './queries';
import type { TenantResponse } from './types';

export interface TenantApiKeyPolicyCardProps {
  tenant: TenantResponse;
  canWrite?: boolean;
}

export function TenantApiKeyPolicyCard({
  tenant,
  canWrite = true,
}: TenantApiKeyPolicyCardProps) {
  const queryClient = useQueryClient();
  const policyQuery = useTenantApiKeyPolicyQuery(tenant.id);
  const [confirmDisable, setConfirmDisable] = useState(false);

  const mutation = useMutation({
    mutationFn: (enabled: boolean) =>
      setTenantApiKeyPolicy(tenant.id, enabled),
    retry: false,
    onSuccess: (policy) => {
      applyTenantPolicyToCaches(queryClient, tenant, policy);
      setConfirmDisable(false);
    },
  });

  if (policyQuery.isPending) {
    return <Card loading title="租户访问密钥策略" />;
  }

  if (policyQuery.isError) {
    return (
      <Card title="租户访问密钥策略">
        <ApiErrorState
          title="无法加载租户访问密钥策略"
          error={policyQuery.error}
          onRetry={() => void policyQuery.refetch()}
        />
      </Card>
    );
  }

  const enabled = policyQuery.data.enabled;
  const mutationError = mutation.error;
  const unknownOutcome =
    mutationError != null && isUnknownOutcomeError(mutationError);

  const errorAlert = mutationError ? (
    <Alert
      type={unknownOutcome ? 'warning' : 'error'}
      showIcon
      title={unknownOutcome ? '策略更新结果未知，请先刷新核对' : '租户策略更新失败'}
      description={
        <Space orientation="vertical" size={4}>
          <span>{getErrorMessage(mutationError)}</span>
          {unknownOutcome ? (
            <>
              <span>
                网络失败或 503 时服务端可能已修改策略；系统不会自动重试，请先刷新核对当前开关。
              </span>
              <div>
                <Button
                  size="small"
                  onClick={() => {
                    mutation.reset();
                    void policyQuery.refetch();
                  }}
                >
                  刷新策略核对
                </Button>
              </div>
            </>
          ) : null}
        </Space>
      }
    />
  ) : null;

  return (
    <>
      <Card title="租户访问密钥策略">
        <Space orientation="vertical" size="middle" className="full-width">
          <Alert type="info" showIcon title={apiKeyPolicyRule} />
          {tenant.status === 'disabled' ? (
            <Alert
              type="warning"
              showIcon
              title="当前租户已禁用"
              description="租户禁用期间新会话与调用会被阻断；此处的 API Key 策略开关不会绕过租户禁用状态。"
            />
          ) : null}
          {!canWrite ? (
            <Alert
              type="info"
              showIcon
              title="当前为只读模式"
              description="只有 platform_admin 可以修改策略；后端仍是最终授权边界。"
            />
          ) : null}
          {!confirmDisable ? errorAlert : null}
          {mutation.isSuccess ? (
            <Alert
              type="success"
              showIcon
              title="租户策略已由后端确认更新"
            />
          ) : null}
          <Flex justify="space-between" align="center" gap="middle" wrap>
            <Typography.Text strong>允许租户用户创建 API Key</Typography.Text>
            {canWrite ? (
              <Switch
                aria-label="租户 API Key 策略"
                checked={enabled}
                loading={mutation.isPending}
                checkedChildren="开启"
                unCheckedChildren="关闭"
                onChange={(nextEnabled) => {
                  mutation.reset();
                  if (nextEnabled) {
                    mutation.mutate(true);
                  } else {
                    setConfirmDisable(true);
                  }
                }}
              />
            ) : (
              <Tag color={enabled ? 'green' : 'default'}>
                {enabled ? '已开启' : '已关闭'}
              </Tag>
            )}
          </Flex>
        </Space>
      </Card>

      {confirmDisable ? (
        <Modal
          open
          title="确认关闭租户访问密钥策略"
          okText="确认关闭"
          cancelText="取消"
          confirmLoading={mutation.isPending}
          closable={!mutation.isPending}
          mask={{ closable: !mutation.isPending }}
          cancelButtonProps={{ disabled: mutation.isPending }}
          okButtonProps={{ danger: true, disabled: mutation.isPending }}
          onCancel={() => {
            if (!mutation.isPending) {
              mutation.reset();
              setConfirmDisable(false);
            }
          }}
          onOk={() => {
            if (!mutation.isPending) mutation.mutate(false);
          }}
        >
          <Space orientation="vertical" size="middle" className="full-width">
            {errorAlert}
            <Alert
              type="warning"
              showIcon
              title="关闭影响"
              description={apiKeyPolicyRule}
            />
          </Space>
        </Modal>
      ) : null}
    </>
  );
}
