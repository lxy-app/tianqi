import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Card,
  Flex,
  Input,
  Select,
  Space,
  Spin,
  Table,
  Tag,
  Typography,
} from 'antd';
import type { TableProps } from 'antd';
import { useEffect, useRef, useState } from 'react';
import { ApiError, getErrorMessage } from '../../shared/api/errors';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { replaceGroupMembers } from '../governance/api';
import { isLocalGroup } from '../governance/groupLabels';
import {
  groupMemberSnapshotQueryKey,
  groupMembersQueryRoot,
  groupsQueryKeyFor,
  useAllGroupMembersQuery,
  useGroupMembersQuery,
  useUserDirectoryOptionsQuery,
} from '../governance/queries';
import type {
  Group,
  GroupListResponse,
  GroupMember,
} from '../governance/types';
import type { UserStatus } from '../auth/types';
import type { AdminUser } from '../users/types';
import type {
  GroupMemberSnapshot,
  UserDirectoryBatch,
} from './memberDirectory';
import { sameIdSet } from './groupForm';
import { replaceGroupInList } from './groupCache';

interface UserLabel {
  id: string;
  display_name: string;
  email: string | null;
  status: UserStatus;
}

function toUserLabel(user: GroupMember | AdminUser): UserLabel {
  return {
    id: user.id,
    display_name: user.display_name,
    email: user.email ?? null,
    status: user.status,
  };
}

function userStatusTag(status: UserStatus) {
  return (
    <Tag color={status === 'active' ? 'green' : 'red'}>
      {status === 'active' ? '正常' : '已禁用'}
    </Tag>
  );
}

const memberColumns: TableProps<GroupMember>['columns'] = [
  {
    title: '姓名',
    dataIndex: 'display_name',
    key: 'display_name',
    render: (value: string, member) => value || member.email || member.id,
  },
  {
    title: '邮箱',
    dataIndex: 'email',
    key: 'email',
    render: (value: string | null | undefined) => value || '—',
  },
  {
    title: '状态',
    dataIndex: 'status',
    key: 'status',
    width: 110,
    render: (status: UserStatus) => userStatusTag(status),
  },
  {
    title: '用户 ID',
    dataIndex: 'id',
    key: 'id',
    ellipsis: true,
  },
];

export function GroupMembersTab({
  group,
  tenantId,
  directoryTenantId,
}: {
  group: Group;
  tenantId?: string;
  directoryTenantId?: string;
}) {
  const local = isLocalGroup(group);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [searchInput, setSearchInput] = useState('');
  const [query, setQuery] = useState('');

  const membersQuery = useGroupMembersQuery(
    group.id,
    {
      page,
      page_size: pageSize,
      query: query || undefined,
    },
    true,
  );

  return (
    <Space orientation="vertical" size="middle" className="full-width">
      <Typography.Title level={5}>当前成员</Typography.Title>
      <Flex gap="small" wrap align="center" justify="space-between">
        <Input.Search
          aria-label="搜索组成员"
          placeholder="搜索成员姓名或邮箱"
          allowClear
          value={searchInput}
          onChange={(event) => setSearchInput(event.target.value)}
          onSearch={(value) => {
            setQuery(value.trim());
            setPage(1);
          }}
          style={{ maxWidth: 360 }}
        />
        {membersQuery.data ? (
          <Typography.Text type="secondary">
            共 {membersQuery.data.total} 个成员
          </Typography.Text>
        ) : null}
      </Flex>

      {membersQuery.isPending ? (
        <div role="status" aria-label="正在加载成员列表">
          <Space size={8}>
            <Spin size="small" />
            <Typography.Text type="secondary">
              正在加载成员列表…
            </Typography.Text>
          </Space>
        </div>
      ) : membersQuery.isError ? (
        <ApiErrorState
          title="无法加载组成员列表"
          error={membersQuery.error}
          onRetry={() => void membersQuery.refetch()}
        />
      ) : (
        <Table<GroupMember>
          rowKey="id"
          aria-label="当前成员列表"
          size="small"
          columns={memberColumns}
          dataSource={membersQuery.data.items}
          loading={membersQuery.isFetching}
          scroll={{ x: 720 }}
          locale={{
            emptyText: query
              ? '没有符合搜索条件的成员'
              : local
                ? '该本地组暂无成员'
                : '该 IdP 组暂无同步成员',
          }}
          pagination={{
            current: membersQuery.data.page,
            pageSize: membersQuery.data.page_size,
            total: membersQuery.data.total,
            showSizeChanger: true,
            showTotal: (total) => `共 ${total} 个成员`,
            onChange: (nextPage, nextPageSize) => {
              setPage(nextPageSize === pageSize ? nextPage : 1);
              setPageSize(nextPageSize);
            },
          }}
        />
      )}

      {local ? (
        <LocalGroupMemberEditor
          group={group}
          tenantId={tenantId}
          directoryTenantId={directoryTenantId}
        />
      ) : (
        <Alert
          type="info"
          showIcon
          title="IdP 组成员只读"
          description="同步来源：身份提供方（IdP）通过 OIDC 登录同步的 group 声明。IdP 组不支持手工添加、移除成员或清空，页面不会发起成员写请求；成员变化在用户经 IdP 登录同步时更新。"
        />
      )}
    </Space>
  );
}

function LocalGroupMemberEditor({
  group,
  tenantId,
  directoryTenantId,
}: {
  group: Group;
  tenantId?: string;
  directoryTenantId?: string;
}) {
  const snapshotQuery = useAllGroupMembersQuery(group.id, true);

  return (
    <Card
      size="small"
      title="维护组成员（全量替换）"
      aria-label="本地组成员编辑"
    >
      {snapshotQuery.isPending ? (
        <Space size={8}>
          <Spin size="small" />
          <Typography.Text type="secondary">
            正在分页加载完整成员名单，用于初始化全量草稿（避免误删未加载成员）…
          </Typography.Text>
        </Space>
      ) : snapshotQuery.isError ? (
        <Space orientation="vertical" size="small" className="full-width">
          <Alert
            type="error"
            showIcon
            title="完整成员名单加载失败，已暂停全量保存"
            description={`${getErrorMessage(snapshotQuery.error)}。为防止因未加载页而误删现有成员，成员多选与保存已停用，请重试加载。`}
          />
          <div>
            <Button
              size="small"
              onClick={() => void snapshotQuery.refetch()}
            >
              重试加载完整成员
            </Button>
          </div>
        </Space>
      ) : (
        <LocalGroupMemberDraft
          group={group}
          snapshot={snapshotQuery.data}
          tenantId={tenantId}
          directoryTenantId={directoryTenantId}
        />
      )}
    </Card>
  );
}

function LocalGroupMemberDraft({
  group,
  snapshot,
  tenantId,
  directoryTenantId,
}: {
  group: Group;
  snapshot: GroupMemberSnapshot;
  tenantId?: string;
  directoryTenantId?: string;
}) {
  const queryClient = useQueryClient();
  const [draftIds, setDraftIds] = useState<string[] | null>(null);
  const [directorySearch, setDirectorySearch] = useState('');
  const [pickedLabels, setPickedLabels] = useState<
    Record<string, UserLabel>
  >({});
  const searchTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    return () => {
      if (searchTimer.current) clearTimeout(searchTimer.current);
    };
  }, []);

  const directoryQuery = useUserDirectoryOptionsQuery(
    directorySearch,
    true,
    directoryTenantId,
  );
  const selectedIds = draftIds ?? snapshot.userIds;
  const dirty = !sameIdSet(selectedIds, snapshot.userIds);

  const labelLookup = new Map<string, UserLabel>();
  for (const member of snapshot.items) {
    labelLookup.set(member.id, toUserLabel(member));
  }
  for (const user of directoryQuery.data?.items ?? []) {
    labelLookup.set(user.id, toUserLabel(user));
  }
  for (const label of Object.values(pickedLabels)) {
    labelLookup.set(label.id, label);
  }

  const optionLabels = new Map<string, UserLabel>();
  for (const user of directoryQuery.data?.items ?? []) {
    optionLabels.set(user.id, toUserLabel(user));
  }
  for (const id of selectedIds) {
    const known = labelLookup.get(id);
    optionLabels.set(
      id,
      known ?? { id, display_name: id, email: null, status: 'active' },
    );
  }

  const selectOptions = [...optionLabels.values()].map((user) => ({
    value: user.id,
    label: `${user.display_name || user.email || user.id}${user.status === 'disabled' ? '（已禁用）' : ''}`,
  }));

  const saveMutation = useMutation({
    mutationFn: (userIds: string[]) =>
      replaceGroupMembers(group.id, userIds),
    retry: false,
    onSuccess: (savedGroup, userIds) => {
      setDraftIds(userIds);
      const nextMembers: GroupMember[] = userIds.map((id) => {
        const label = labelLookup.get(id);
        return {
          id,
          display_name: label?.display_name ?? id,
          email: label?.email ?? null,
          status: label?.status ?? 'active',
        };
      });
      queryClient.setQueryData<GroupMemberSnapshot>(
        groupMemberSnapshotQueryKey(group.id),
        (current) => ({
          items: nextMembers,
          userIds,
          total: userIds.length,
          complete: current?.complete ?? true,
        }),
      );
      const updatedGroup: Group = {
        ...group,
        ...savedGroup,
        member_count: savedGroup.member_count ?? userIds.length,
      };
      queryClient.setQueryData<GroupListResponse>(
        groupsQueryKeyFor(tenantId),
        (current) => replaceGroupInList(current, updatedGroup),
      );
      void queryClient.invalidateQueries({
        queryKey: groupMembersQueryRoot(group.id),
      });
    },
  });

  const updateDraft = (nextIds: string[]) => {
    const nextPicked: Record<string, UserLabel> = { ...pickedLabels };
    for (const id of nextIds) {
      if (!nextPicked[id]) {
        const known = labelLookup.get(id);
        if (known) nextPicked[id] = known;
      }
    }
    setPickedLabels(nextPicked);
    setDraftIds(nextIds);
    if (saveMutation.error || saveMutation.isSuccess) saveMutation.reset();
  };

  const handleSearch = (value: string, immediate = false) => {
    if (searchTimer.current) clearTimeout(searchTimer.current);
    if (immediate) {
      setDirectorySearch(value);
      return;
    }
    searchTimer.current = setTimeout(() => {
      setDirectorySearch(value);
    }, 300);
  };

  const directoryData: UserDirectoryBatch | undefined = directoryQuery.data;
  const directoryIncomplete = Boolean(directoryData && !directoryData.complete);
  const savedLabelCount = selectedIds.length;

  return (
    <Space orientation="vertical" size="small" className="full-width">
      <Typography.Text type="secondary">
        保存时会以当前已选用户 ID 全量替换该组成员（user_ids），与下拉当前页无关；未取消选择的成员全部保留。
      </Typography.Text>

      {!snapshot.complete ? (
        <Alert
          type="warning"
          showIcon
          title="成员分页未完整加载，已禁用保存以避免误删"
          description={`该组成员共 ${snapshot.total} 人，当前已分页加载 ${snapshot.items.length} 人。后端单次全量替换上限为 1000 人；请缩小成员规模或通过受控渠道处理后再操作。`}
        />
      ) : null}

      {directoryIncomplete ? (
        <Alert
          type="info"
          showIcon
          title={`用户目录共 ${directoryData?.total ?? 0} 人，下拉仅预加载 ${directoryData?.items.length ?? 0} 人（分页不完整）`}
          description="可在多选框中输入关键字搜索后端完整用户目录找到其余用户。已选成员不因分页或搜索过滤而丢失，未取消的成员在保存时都会保留。"
        />
      ) : null}

      {directoryQuery.isError ? (
        <Alert
          type="warning"
          showIcon
          title="用户目录选项加载失败"
          description={`${getErrorMessage(directoryQuery.error)}。已选成员草稿不受影响，可重试目录加载；已加载成员标签已保留。`}
          action={
            <Button
              size="small"
              onClick={() => void directoryQuery.refetch()}
            >
              重试用户目录
            </Button>
          }
        />
      ) : null}

      {selectedIds.length === 0 ? (
        <Alert
          type="warning"
          showIcon
          title="当前成员草稿为空"
          description="点击「保存成员」将发送 user_ids: [] 清空该组全部成员。"
        />
      ) : null}

      {saveMutation.error ? (
        <Alert
          type="error"
          showIcon
          title="成员保存失败，草稿已保留"
          description={
            saveMutation.error instanceof ApiError &&
            saveMutation.error.status === 409
              ? `${getErrorMessage(saveMutation.error)}（组成员写冲突或目标组为只读 IdP 组，请核对后重试。）`
              : getErrorMessage(saveMutation.error)
          }
        />
      ) : null}

      {saveMutation.isSuccess && !dirty ? (
        <Alert
          type="success"
          showIcon
          title="成员已由后端确认更新（全量替换完成）"
          description={`当前成员共 ${savedLabelCount} 人。`}
        />
      ) : null}

      <Select
        mode="multiple"
        aria-label="组成员多选"
        placeholder="输入姓名或邮箱搜索用户目录；可多选，清空后保存即清空成员"
        showSearch
        allowClear
        filterOption={false}
        value={selectedIds}
        options={selectOptions}
        loading={directoryQuery.isFetching}
        disabled={!snapshot.complete || saveMutation.isPending}
        onSearch={(value) => handleSearch(value)}
        onClear={() => handleSearch('', true)}
        onChange={(values: string[]) => updateDraft(values)}
        className="full-width"
      />

      <Flex gap="small" wrap align="center">
        <Button
          type="primary"
          loading={saveMutation.isPending}
          disabled={
            !snapshot.complete || !dirty || saveMutation.isPending
          }
          onClick={() => saveMutation.mutate(selectedIds)}
        >
          保存成员
        </Button>
        <Button
          disabled={
            !snapshot.complete ||
            saveMutation.isPending ||
            selectedIds.length === 0
          }
          onClick={() => updateDraft([])}
        >
          清空成员
        </Button>
        {dirty ? (
          <Button
            disabled={saveMutation.isPending}
            onClick={() => {
              setDraftIds(null);
              if (saveMutation.error || saveMutation.isSuccess) {
                saveMutation.reset();
              }
            }}
          >
            重置草稿
          </Button>
        ) : null}
        <Typography.Text type="secondary">
          {dirty
            ? `草稿已选 ${selectedIds.length} 人（原 ${snapshot.userIds.length} 人），尚未保存`
            : `已选 ${selectedIds.length} 人（与已加载成员一致）`}
        </Typography.Text>
      </Flex>

      {directoryData ? (
        <Typography.Text type="secondary" style={{ fontSize: 12 }}>
          当前下拉已加载用户目录 {directoryData.items.length} /{' '}
          {directoryData.total} 人；输入关键字可搜索全部用户。
        </Typography.Text>
      ) : null}
    </Space>
  );
}
