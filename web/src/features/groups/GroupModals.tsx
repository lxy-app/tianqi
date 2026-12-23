import { useMutation, useQueryClient } from '@tanstack/react-query';
import { Alert, Button, Form, Input, Modal, Space, Typography } from 'antd';
import { useId, useState } from 'react';
import { ApiError, getErrorMessage } from '../../shared/api/errors';
import { createGroup, deleteGroup, renameGroup } from '../governance/api';
import { isLocalGroup } from '../governance/groupLabels';
import {
  groupMembersQueryRoot,
  groupsQueryKeyFor,
} from '../governance/queries';
import type { Group, GroupListResponse } from '../governance/types';
import { validateGroupName } from './groupForm';
import {
  prependGroupToList,
  removeGroupFromList,
  replaceGroupInList,
} from './groupCache';

interface CreateGroupModalProps {
  open: boolean;
  tenantId?: string;
  onClose: () => void;
  onCreated?: (group: Group) => void;
}

export function CreateGroupModal({
  open,
  tenantId,
  onClose,
  onCreated,
}: CreateGroupModalProps) {
  const queryClient = useQueryClient();
  const [name, setName] = useState('');
  const formId = useId();
  const nameError = validateGroupName(name);
  const trimmedName = name.trim();

  const mutation = useMutation({
    mutationFn: (groupName: string) => createGroup(groupName, tenantId),
    retry: false,
    onSuccess: (created) => {
      queryClient.setQueryData<GroupListResponse>(
        groupsQueryKeyFor(tenantId),
        (current) => prependGroupToList(current, created),
      );
      onCreated?.(created);
      onClose();
    },
  });

  const submit = () => {
    if (nameError || mutation.isPending) return;
    mutation.mutate(trimmedName);
  };

  return (
    <Modal
      open={open}
      title="新建本地组"
      keyboard
      mask={{ closable: !mutation.isPending }}
      closable={!mutation.isPending}
      onCancel={() => {
        if (!mutation.isPending) onClose();
      }}
      footer={
        <>
          <Button disabled={mutation.isPending} onClick={onClose}>
            取消
          </Button>
          <Button
            type="primary"
            htmlType="submit"
            form={formId}
            loading={mutation.isPending}
            disabled={Boolean(nameError)}
          >
            创建
          </Button>
        </>
      }
    >
      <Form
        id={formId}
        layout="vertical"
        onFinish={submit}
        requiredMark
      >
        {mutation.error ? (
          <Alert
            type="error"
            showIcon
            title="创建分组失败，输入草稿已保留"
            description={
              mutation.error instanceof ApiError &&
              mutation.error.status === 409
                ? `${getErrorMessage(mutation.error)}（同来源下组名不可重复；如需与 IdP 同名组共存，请确认来源或调整命名。）`
                : getErrorMessage(mutation.error)
            }
            style={{ marginBottom: 16 }}
          />
        ) : null}
        <Form.Item
          label="组名称"
          required
          validateStatus={nameError ? 'error' : undefined}
          help={
            nameError ??
            '创建 source 为 local 的本地组；与 IdP 同名组按来源和 UUID 区分，互不覆盖。'
          }
        >
          <Input
            aria-label="组名称"
            value={name}
            maxLength={120}
            autoComplete="off"
            placeholder="例如：研发一组"
            onChange={(event) => {
              setName(event.target.value);
              if (mutation.error) mutation.reset();
            }}
          />
        </Form.Item>
      </Form>
    </Modal>
  );
}

interface RenameGroupModalProps {
  open: boolean;
  group: Group;
  tenantId?: string;
  onClose: () => void;
  onRenamed?: (group: Group) => void;
}

export function RenameGroupModal({
  open,
  group,
  tenantId,
  onClose,
  onRenamed,
}: RenameGroupModalProps) {
  const queryClient = useQueryClient();
  const [name, setName] = useState(group.name);
  const formId = useId();
  const nameError = validateGroupName(name);
  const local = isLocalGroup(group);

  const mutation = useMutation({
    mutationFn: (nextName: string) => renameGroup(group.id, nextName),
    retry: false,
    onSuccess: (saved) => {
      const merged: Group = { ...group, ...saved };
      queryClient.setQueryData<GroupListResponse>(
        groupsQueryKeyFor(tenantId),
        (current) => replaceGroupInList(current, merged),
      );
      onRenamed?.(merged);
      onClose();
    },
  });

  const submit = () => {
    if (!local || nameError || mutation.isPending) return;
    mutation.mutate(name.trim());
  };

  return (
    <Modal
      open={open}
      title={`改名本地组：${group.name}`}
      keyboard
      mask={{ closable: !mutation.isPending }}
      closable={!mutation.isPending}
      onCancel={() => {
        if (!mutation.isPending) onClose();
      }}
      footer={
        <>
          <Button disabled={mutation.isPending} onClick={onClose}>
            取消
          </Button>
          <Button
            type="primary"
            htmlType="submit"
            form={formId}
            loading={mutation.isPending}
            disabled={!local || Boolean(nameError)}
          >
            保存名称
          </Button>
        </>
      }
    >
      {!local ? (
        <Alert
          type="info"
          showIcon
          title="IdP 组只读，不支持改名"
          description="IdP 组名称由身份提供方同步维护。"
        />
      ) : (
        <Form id={formId} layout="vertical" onFinish={submit} requiredMark>
          {mutation.error ? (
            <Alert
              type="error"
              showIcon
              title="改名失败，草稿已保留"
              description={
                mutation.error instanceof ApiError &&
                mutation.error.status === 409
                  ? `${getErrorMessage(mutation.error)}（可能存在同来源重名；IdP 同名组不受影响。）`
                  : getErrorMessage(mutation.error)
              }
              style={{ marginBottom: 16 }}
            />
          ) : null}
          <Form.Item
            label="组名称"
            required
            validateStatus={nameError ? 'error' : undefined}
            help={nameError ?? '修改后立即生效，组成员与模型授权按组 ID 保持不变。'}
          >
            <Input
              aria-label="组名称"
              value={name}
              maxLength={120}
              autoComplete="off"
              onChange={(event) => {
                setName(event.target.value);
                if (mutation.error) mutation.reset();
              }}
            />
          </Form.Item>
        </Form>
      )}
    </Modal>
  );
}

interface DeleteGroupModalProps {
  open: boolean;
  group: Group;
  tenantId?: string;
  onClose: () => void;
  onDeleted?: (groupId: string) => void;
}

const referenceRisks = [
  '用户成员',
  '模型授权',
  'Route（按模型配置的路由）',
  'API Key 绑定',
  'MCP 策略',
  '历史 Messages 调用归因',
];

export function DeleteGroupModal({
  open,
  group,
  tenantId,
  onClose,
  onDeleted,
}: DeleteGroupModalProps) {
  const queryClient = useQueryClient();
  const [confirmName, setConfirmName] = useState('');
  const formId = useId();
  const local = isLocalGroup(group);

  const mutation = useMutation({
    mutationFn: () => deleteGroup(group.id),
    retry: false,
    onSuccess: () => {
      queryClient.setQueryData<GroupListResponse>(
        groupsQueryKeyFor(tenantId),
        (current) => removeGroupFromList(current, group.id),
      );
      queryClient.removeQueries({
        queryKey: groupMembersQueryRoot(group.id),
      });
      onDeleted?.(group.id);
      onClose();
    },
  });

  const knownNonEmptyReferences =
    (group.member_count ?? 0) > 0 || group.model_ids.length > 0;

  const submit = () => {
    if (!local || confirmName !== group.name || mutation.isPending) return;
    mutation.mutate();
  };

  return (
    <Modal
      open={open}
      title={`删除本地组：${group.name}`}
      keyboard
      mask={{ closable: !mutation.isPending }}
      closable={!mutation.isPending}
      onCancel={() => {
        if (!mutation.isPending) onClose();
      }}
      footer={
        <>
          <Button disabled={mutation.isPending} onClick={onClose}>
            取消
          </Button>
          <Button
            type="primary"
            danger
            htmlType="submit"
            form={formId}
            loading={mutation.isPending}
            disabled={!local || confirmName !== group.name}
          >
            确认删除
          </Button>
        </>
      }
    >
      <Space orientation="vertical" size="middle" className="full-width">
        {!local ? (
          <Alert
            type="info"
            showIcon
            title="IdP 组只读，不支持删除"
          />
        ) : null}
        <Alert
          type="warning"
          showIcon
          title="删除前请确认引用风险"
          description={
            <Space orientation="vertical" size={4}>
              <Typography.Text>
                仅允许删除本地空组，服务端采用引用检查而非级联删除，不会静默抹除成员、授权或历史记录。以下任一引用存在时都会返回 409 并拒绝删除：
              </Typography.Text>
              <Typography.Text>
                {referenceRisks.join('；')}。
              </Typography.Text>
              <Typography.Text type="secondary">
                删除后不可恢复，组 UUID 与其他同名组互不相同，请核对目标分组 ID：{group.id}
              </Typography.Text>
            </Space>
          }
        />
        {knownNonEmptyReferences ? (
          <Alert
            type="warning"
            showIcon
            title="该组当前不是空组，直接删除预计返回 409"
            description={`当前成员数 ${group.member_count ?? '未知'}，授权模型 ${group.model_ids.length} 个。请先进入详情清空成员、移除模型授权并解除 Route 等其他引用后重试。`}
          />
        ) : null}
        {mutation.error ? (
          <Alert
            type="error"
            showIcon
            title={
              mutation.error instanceof ApiError &&
              mutation.error.status === 409
                ? '删除被后端拒绝（409 引用冲突或组不可删除）'
                : '删除失败'
            }
            description={`${getErrorMessage(mutation.error)}。请先在对应页面显式解除上述引用后重试，确认输入已保留。`}
          />
        ) : null}
        <Form id={formId} layout="vertical" onFinish={submit}>
          <Form.Item
            label={`输入组名「${group.name}」确认删除`}
            required
            help="名称需完全一致才会启用删除按钮。"
          >
            <Input
              aria-label="输入组名确认删除"
              value={confirmName}
              autoComplete="off"
              placeholder={group.name}
              onChange={(event) => setConfirmName(event.target.value)}
            />
          </Form.Item>
        </Form>
      </Space>
    </Modal>
  );
}
