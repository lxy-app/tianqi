import type { AssetKind, AssetStatus, ReviewState } from './types';

export const assetKindConfigs: Record<
  AssetKind,
  {
    path: 'models' | 'providers' | 'routes';
    title: string;
    pluralTitle: string;
    createLabel: string;
  }
> = {
  model: {
    path: 'models',
    title: '模型',
    pluralTitle: '模型资产',
    createLabel: '登记模型',
  },
  provider: {
    path: 'providers',
    title: 'Provider',
    pluralTitle: 'Provider 资产',
    createLabel: '登记 Provider',
  },
  route: {
    path: 'routes',
    title: '路由',
    pluralTitle: '路由策略',
    createLabel: '创建路由',
  },
};

export function isAssetKind(value: string): value is AssetKind {
  return value === 'model' || value === 'provider' || value === 'route';
}

export const reviewStateLabels: Record<ReviewState, string> = {
  draft: '历史草稿',
  published: '已发布',
};

export const reviewStateColors: Record<ReviewState, string> = {
  draft: 'default',
  published: 'green',
};

export const assetStatusLabels: Record<AssetStatus, string> = {
  draft: '历史草稿',
  published: '已发布',
  disabled: '已禁用',
};

export const assetStatusOptions = Object.entries(assetStatusLabels).map(
  ([value, label]) => ({ value: value as AssetStatus, label }),
);
