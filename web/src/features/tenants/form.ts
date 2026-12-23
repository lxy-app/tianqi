import type {
  CreateIdentityBindingRequest,
  CreateTenantRequest,
  TenantResponse,
  UpdateTenantRequest,
} from './types';

export const SLUG_MIN_LENGTH = 2;
export const SLUG_MAX_LENGTH = 32;
export const TENANT_NAME_MAX_LENGTH = 100;
export const TENANT_DESCRIPTION_MAX_LENGTH = 500;
export const ISSUER_MAX_LENGTH = 512;
export const SUBJECT_MAX_LENGTH = 255;

const CONTROL_CHAR_PATTERN = /\p{Cc}/u;

export type TenantFormMode = 'create' | 'edit';

export interface TenantFormValues {
  slug: string;
  name: string;
  description: string;
}

export interface TenantFormErrors {
  slug?: string;
  name?: string;
  description?: string;
}

function countChars(value: string): number {
  return Array.from(value).length;
}

/**
 * Mirrors backend domain tenant.rs validate_slug after trimming:
 * 2..=32 chars, leading lowercase ASCII letter, only [a-z0-9-], no trailing '-'
 * and no consecutive '--'.
 */
export function tenantSlugError(value: string): string | undefined {
  const slug = value.trim();
  if (!slug) return '请输入 Slug。';
  const length = countChars(slug);
  if (length < SLUG_MIN_LENGTH || length > SLUG_MAX_LENGTH) {
    return 'Slug 长度须为 2–32 个字符。';
  }
  if (
    !/^[a-z][a-z0-9-]*$/.test(slug) ||
    slug.endsWith('-') ||
    slug.includes('--')
  ) {
    return 'Slug 须以小写字母开头，只能包含小写字母、数字和单个连字符（-），不能以连字符结尾，也不能包含连续连字符。';
  }
  return undefined;
}

/**
 * Mirrors backend domain tenant.rs validate_name on the trimmed value.
 */
export function tenantNameError(value: string): string | undefined {
  const name = value.trim();
  if (!name) return '请输入租户名称。';
  if (countChars(name) > TENANT_NAME_MAX_LENGTH) {
    return '租户名称不能超过 100 个字符。';
  }
  if (CONTROL_CHAR_PATTERN.test(name)) {
    return '租户名称不能包含控制字符（如换行符）。';
  }
  return undefined;
}

/**
 * Mirrors backend normalize_description: trim, empty becomes None, otherwise
 * at most 500 chars and no control characters.
 */
export function tenantDescriptionError(value: string): string | undefined {
  const description = value.trim();
  if (!description) return undefined;
  if (countChars(description) > TENANT_DESCRIPTION_MAX_LENGTH) {
    return '租户描述不能超过 500 个字符。';
  }
  if (CONTROL_CHAR_PATTERN.test(description)) {
    return '租户描述不能包含控制字符（如换行符）。';
  }
  return undefined;
}

export function normalizeTenantDescription(
  value: string,
): string | undefined {
  const trimmed = value.trim();
  return trimmed ? trimmed : undefined;
}

export function tenantFormValuesFromTenant(
  tenant?: TenantResponse | null,
): TenantFormValues {
  return {
    slug: tenant?.slug ?? '',
    name: tenant?.name ?? '',
    description: tenant?.description ?? '',
  };
}

export function tenantFormErrors(
  values: TenantFormValues,
  mode: TenantFormMode,
): TenantFormErrors {
  const errors: TenantFormErrors = {};
  if (mode === 'create') {
    const slugError = tenantSlugError(values.slug);
    if (slugError) errors.slug = slugError;
  }
  const nameError = tenantNameError(values.name);
  if (nameError) errors.name = nameError;
  const descriptionError = tenantDescriptionError(values.description);
  if (descriptionError) errors.description = descriptionError;
  return errors;
}

export function hasTenantFormErrors(errors: TenantFormErrors): boolean {
  return Boolean(errors.slug ?? errors.name ?? errors.description);
}

/**
 * Only allowed keys are emitted because CreateTenantRequest uses
 * `deny_unknown_fields` on the backend; empty description is omitted so it
 * deserializes as None.
 */
export function buildCreateTenantRequest(
  values: TenantFormValues,
): CreateTenantRequest {
  const description = normalizeTenantDescription(values.description);
  return {
    slug: values.slug.trim(),
    name: values.name.trim(),
    ...(description !== undefined ? { description } : {}),
  };
}

/**
 * Update never includes slug (immutable and rejected by deny_unknown_fields).
 * Omitting description (or sending null on backend) clears an existing one.
 */
export function buildUpdateTenantRequest(
  values: TenantFormValues,
): UpdateTenantRequest {
  const description = normalizeTenantDescription(values.description);
  return {
    name: values.name.trim(),
    ...(description !== undefined ? { description } : {}),
  };
}

export function identityIssuerError(value: string): string | undefined {
  const issuer = value.trim();
  if (!issuer) return '请输入签发方（Issuer）。';
  if (countChars(issuer) > ISSUER_MAX_LENGTH) {
    return 'Issuer 不能超过 512 个字符。';
  }
  if (CONTROL_CHAR_PATTERN.test(issuer)) {
    return 'Issuer 不能包含控制字符。';
  }
  return undefined;
}

export function identitySubjectError(value: string): string | undefined {
  const subject = value.trim();
  if (!subject) return '请输入主体（Subject）。';
  if (countChars(subject) > SUBJECT_MAX_LENGTH) {
    return 'Subject 不能超过 255 个字符。';
  }
  if (CONTROL_CHAR_PATTERN.test(subject)) {
    return 'Subject 不能包含控制字符。';
  }
  return undefined;
}

export function buildCreateIdentityBindingRequest(values: {
  issuer: string;
  subject: string;
}): CreateIdentityBindingRequest {
  return {
    issuer: values.issuer.trim(),
    subject: values.subject.trim(),
  };
}
