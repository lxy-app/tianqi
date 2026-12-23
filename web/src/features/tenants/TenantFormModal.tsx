import { useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { Alert, Button, Form, Input, Modal, Space } from 'antd';
import { ApiError, getErrorMessage } from '../../shared/api/errors';
import { createTenant, isUnknownOutcomeError, updateTenant } from './api';
import {
  buildCreateTenantRequest,
  buildUpdateTenantRequest,
  hasTenantFormErrors,
  tenantFormErrors,
  tenantFormValuesFromTenant,
} from './form';
import type { TenantFormMode, TenantFormValues } from './form';
import {
  applyTenantToCaches,
  tenantDetailQueryKey,
  tenantListQueryKey,
} from './queries';
import type {
  CreateTenantRequest,
  TenantResponse,
  UpdateTenantRequest,
} from './types';

export interface TenantFormModalProps {
  open: boolean;
  mode: TenantFormMode;
  tenant?: TenantResponse | null;
  onClose: () => void;
  onSaved?: (tenant: TenantResponse) => void;
}

type SubmitVariables =
  | { mode: 'create'; body: CreateTenantRequest }
  | { mode: 'edit'; tenantId: string; body: UpdateTenantRequest };

export function TenantFormModal(props: TenantFormModalProps) {
  if (!props.open) return null;
  return <TenantFormModalDialog {...props} />;
}

function TenantFormModalDialog({
  mode,
  tenant,
  onClose,
  onSaved,
}: TenantFormModalProps) {
  const queryClient = useQueryClient();
  const [values, setValues] = useState<TenantFormValues>(() =>
    tenantFormValuesFromTenant(mode === 'edit' ? tenant : null),
  );
  const [submitted, setSubmitted] = useState(false);
  const [touched, setTouched] = useState<
    Partial<Record<keyof TenantFormValues, boolean>>
  >({});
  const [verifyRequested, setVerifyRequested] = useState(false);

  const errors = tenantFormErrors(values, mode);

  const mutation = useMutation({
    mutationFn: (variables: SubmitVariables) =>
      variables.mode === 'create'
        ? createTenant(variables.body)
        : updateTenant(variables.tenantId, variables.body),
    retry: false,
    onSuccess: ({ tenant: saved }) => {
      applyTenantToCaches(queryClient, saved);
      onSaved?.(saved);
      onClose();
    },
  });

  const updateValue = (field: keyof TenantFormValues, value: string) => {
    setValues((current) => ({ ...current, [field]: value }));
    setTouched((current) => ({ ...current, [field]: true }));
    setVerifyRequested(false);
    if (mutation.error) mutation.reset();
  };

  const submit = () => {
    if (mutation.isPending) return;
    setSubmitted(true);
    if (hasTenantFormErrors(errors)) return;
    setVerifyRequested(false);
    if (mode === 'create') {
      mutation.mutate({
        mode: 'create',
        body: buildCreateTenantRequest(values),
      });
    } else {
      mutation.mutate({
        mode: 'edit',
        tenantId: tenant?.id ?? '',
        body: buildUpdateTenantRequest(values),
      });
    }
  };

  const showFieldError = (field: keyof TenantFormValues) =>
    Boolean((submitted || touched[field]) && errors[field]);

  const mutationError = mutation.error;
  const unknownOutcome =
    mutationError != null && isUnknownOutcomeError(mutationError);
  const conflict =
    mutationError instanceof ApiError && mutationError.status === 409;

  const refreshToVerify = () => {
    void queryClient.invalidateQueries({ queryKey: tenantListQueryKey });
    if (mode === 'edit' && tenant) {
      void queryClient.invalidateQueries({
        queryKey: tenantDetailQueryKey(tenant.id),
      });
    }
    setVerifyRequested(true);
  };

  return (
    <Modal
      open
      title={mode === 'create' ? '新建租户' : '编辑租户'}
      okText={mode === 'create' ? '创建租户' : '保存修改'}
      cancelText="取消"
      confirmLoading={mutation.isPending}
      closable={!mutation.isPending}
      mask={{ closable: !mutation.isPending }}
      cancelButtonProps={{ disabled: mutation.isPending }}
      okButtonProps={{ disabled: mutation.isPending }}
      onCancel={() => {
        if (!mutation.isPending) onClose();
      }}
      onOk={submit}
    >
      <Form layout="vertical" onFinish={submit}>
        <Space orientation="vertical" size="middle" className="full-width">
          {mutationError ? (
            <Alert
              type={unknownOutcome ? 'warning' : 'error'}
              showIcon
              title={
                unknownOutcome
                  ? mode === 'create'
                    ? '创建结果未知，请先刷新核对'
                    : '保存结果未知，请先刷新核对'
                  : mode === 'create'
                    ? '创建租户失败，输入已保留'
                    : '保存租户失败，输入已保留'
              }
              description={
                <Space orientation="vertical" size={4}>
                  <span>{getErrorMessage(mutationError)}</span>
                  {unknownOutcome ? (
                    <>
                      <span>
                        网络失败、超时或 503 时服务端可能已提交。系统不会自动重试；请先刷新并核对实际结果，确认未生效后再重试。
                      </span>
                      <div>
                        <Button size="small" onClick={refreshToVerify}>
                          刷新核对
                        </Button>
                      </div>
                    </>
                  ) : null}
                  {conflict ? (
                    <span>
                      {mode === 'create'
                        ? 'Slug 可能已被其他租户占用，请更换 Slug 后重试。'
                        : '提交内容与现有租户记录冲突，请核对后重试。'}
                    </span>
                  ) : null}
                  {verifyRequested ? (
                    <span>已请求刷新最新数据，请核对列表或详情后再决定是否重试。</span>
                  ) : null}
                </Space>
              }
            />
          ) : null}

          <Form.Item
            label="Slug"
            required={mode === 'create'}
            validateStatus={
              showFieldError('slug') && errors.slug ? 'error' : undefined
            }
            help={
              showFieldError('slug') && errors.slug
                ? errors.slug
                : mode === 'edit'
                  ? 'Slug 是租户稳定标识，创建后不可修改。'
                  : '2–32 个字符，小写字母开头，仅含小写字母、数字和单个连字符（-），不能以连字符结尾。'
            }
          >
            <Input
              aria-label="Slug"
              value={values.slug}
              placeholder="例如：tenant-a"
              autoComplete="off"
              disabled={mode === 'edit' || mutation.isPending}
              onChange={(event) => updateValue('slug', event.target.value)}
            />
          </Form.Item>

          <Form.Item
            label="租户名称"
            required
            validateStatus={
              showFieldError('name') && errors.name ? 'error' : undefined
            }
            help={
              showFieldError('name') && errors.name
                ? errors.name
                : '1–100 个字符，保存时自动去除首尾空格。'
            }
          >
            <Input
              aria-label="租户名称"
              value={values.name}
              placeholder="例如：研发一部"
              autoComplete="off"
              disabled={mutation.isPending}
              onChange={(event) => updateValue('name', event.target.value)}
            />
          </Form.Item>

          <Form.Item
            label="租户描述"
            validateStatus={
              showFieldError('description') && errors.description
                ? 'error'
                : undefined
            }
            help={
              showFieldError('description') && errors.description
                ? errors.description
                : '可选，最多 500 个字符；留空表示无描述。'
            }
          >
            <Input.TextArea
              aria-label="租户描述"
              value={values.description}
              placeholder="填写租户用途说明（可选）"
              rows={3}
              disabled={mutation.isPending}
              onChange={(event) => updateValue('description', event.target.value)}
            />
          </Form.Item>
        </Space>
      </Form>
    </Modal>
  );
}
