import { Button, Select, Space, Typography } from 'antd';
import type { CSSProperties } from 'react';
import { useTenantScope } from './useTenantScope';

export interface TenantScopeSelectProps {
  className?: string;
  style?: CSSProperties;
  onTenantChange?: (tenantId: string | undefined) => void;
  resetParamsOnChange?: readonly string[];
}

export function TenantScopeSelect({
  className,
  style,
  onTenantChange,
  resetParamsOnChange,
}: TenantScopeSelectProps) {
  const scope = useTenantScope();
  if (!scope.isPlatformAdmin) return null;

  const options = scope.tenants.map((tenant) => ({
    value: tenant.id,
    label:
      tenant.status === 'disabled'
        ? `${tenant.name}（${tenant.slug}，已禁用）`
        : `${tenant.name}（${tenant.slug}）`,
  }));
  if (
    scope.tenantId &&
    !options.some((option) => option.value === scope.tenantId)
  ) {
    options.unshift({
      value: scope.tenantId,
      label: scope.selectedTenant
        ? `${scope.selectedTenant.name}（${scope.selectedTenant.slug}）`
        : scope.tenantId,
    });
  }

  return (
    <Space className={className} style={style} size={8} wrap>
      <Typography.Text type="secondary">租户范围</Typography.Text>
      <Select
        aria-label="租户范围"
        showSearch
        optionFilterProp="label"
        value={scope.tenantId ?? scope.defaultTenant?.id}
        placeholder="默认租户（default）"
        loading={scope.tenantsQuery.isPending}
        options={options}
        status={scope.tenantsQuery.isError ? 'warning' : undefined}
        onChange={(value: string) => {
          scope.setTenantId(value, resetParamsOnChange);
          onTenantChange?.(value);
        }}
        style={{ minWidth: 240 }}
      />
      {scope.tenantsQuery.isError ? (
        <Button
          size="small"
          type="link"
          onClick={() => void scope.tenantsQuery.refetch()}
        >
          刷新租户列表
        </Button>
      ) : null}
    </Space>
  );
}
