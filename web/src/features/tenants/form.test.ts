import { describe, expect, it } from 'vitest';
import {
  buildCreateIdentityBindingRequest,
  buildCreateTenantRequest,
  buildUpdateTenantRequest,
  hasTenantFormErrors,
  identityIssuerError,
  identitySubjectError,
  tenantDescriptionError,
  tenantFormErrors,
  tenantFormValuesFromTenant,
  tenantNameError,
  tenantSlugError,
} from './form';
import type { TenantResponse } from './types';

describe('tenant form validation and payloads', () => {
  it('validates slug with backend domain rules after trimming', () => {
    expect(tenantSlugError('')).toBeTruthy();
    expect(tenantSlugError('a')).toMatch(/2–32/);
    expect(tenantSlugError('a'.repeat(33))).toMatch(/2–32/);
    expect(tenantSlugError('a1')).toBeUndefined();
    expect(tenantSlugError('a'.repeat(32))).toBeUndefined();
    expect(tenantSlugError('team-a-1')).toBeUndefined();
    expect(tenantSlugError('  team-a  ')).toBeUndefined();

    for (const invalid of [
      '1team',
      'Team',
      '-team',
      'team-',
      'team--a',
      'team_a',
      'tëam',
    ]) {
      expect(tenantSlugError(invalid)).toBeTruthy();
    }
  });

  it('validates name length and control characters on trimmed value', () => {
    expect(tenantNameError('   ')).toBe('请输入租户名称。');
    expect(tenantNameError('  租户 A  ')).toBeUndefined();
    expect(tenantNameError('名'.repeat(100))).toBeUndefined();
    expect(tenantNameError('名'.repeat(101))).toMatch(/100/);
    expect(tenantNameError('bad\nname')).toMatch(/控制字符/);
    expect(tenantNameError('name\u0000x')).toMatch(/控制字符/);
    // Backend trims before checking control characters.
    expect(tenantNameError('name\n')).toBeUndefined();
  });

  it('normalizes empty description to omitted and enforces 500 chars', () => {
    expect(tenantDescriptionError('')).toBeUndefined();
    expect(tenantDescriptionError('   ')).toBeUndefined();
    expect(tenantDescriptionError('描'.repeat(500))).toBeUndefined();
    expect(tenantDescriptionError('描'.repeat(501))).toMatch(/500/);
    expect(tenantDescriptionError('line1\tline2')).toMatch(/控制字符/);

    const withoutDescription = buildCreateTenantRequest({
      slug: ' team-a ',
      name: ' 研发一组 ',
      description: '   ',
    });
    expect(withoutDescription).toEqual({
      slug: 'team-a',
      name: '研发一组',
    });
    expect('description' in withoutDescription).toBe(false);

    const withDescription = buildCreateTenantRequest({
      slug: 'team-a',
      name: '研发一组',
      description: '  核心研发  ',
    });
    expect(withDescription).toEqual({
      slug: 'team-a',
      name: '研发一组',
      description: '核心研发',
    });
  });

  it('builds update payloads without immutable slug and supports clearing description', () => {
    const update = buildUpdateTenantRequest({
      slug: 'must-not-be-sent',
      name: '  新名称  ',
      description: '   ',
    });
    expect(update).toEqual({ name: '新名称' });
    expect('slug' in update).toBe(false);
    expect('description' in update).toBe(false);

    expect(
      buildUpdateTenantRequest({
        slug: 'team-a',
        name: '名称',
        description: ' 新描述 ',
      }),
    ).toEqual({ name: '名称', description: '新描述' });
  });

  it('aggregates form errors by mode and reads initial values from tenant', () => {
    const values = { slug: 'Bad', name: '', description: 'x'.repeat(501) };
    const createErrors = tenantFormErrors(values, 'create');
    expect(createErrors.slug).toBeTruthy();
    expect(createErrors.name).toBeTruthy();
    expect(createErrors.description).toBeTruthy();
    expect(hasTenantFormErrors(createErrors)).toBe(true);

    const editErrors = tenantFormErrors(values, 'edit');
    expect(editErrors.slug).toBeUndefined();
    expect(editErrors.name).toBeTruthy();

    expect(hasTenantFormErrors({})).toBe(false);
    expect(hasTenantFormErrors({ name: 'x' })).toBe(true);

    const tenant = {
      slug: 'team-a',
      name: '研发一组',
      description: null,
    } as TenantResponse;
    expect(tenantFormValuesFromTenant(tenant)).toEqual({
      slug: 'team-a',
      name: '研发一组',
      description: '',
    });
  });

  it('validates identity issuer (512) and subject (255) rules', () => {
    expect(identityIssuerError('  ')).toBeTruthy();
    const prefix = 'https://idp.example.com/';
    expect(
      identityIssuerError(prefix + 'a'.repeat(512 - prefix.length)),
    ).toBeUndefined();
    expect(
      identityIssuerError(prefix + 'a'.repeat(513 - prefix.length)),
    ).toMatch(/512/);
    expect(identityIssuerError('https://idp.example.com\n')).toBeUndefined();
    expect(identityIssuerError('bad\nissuer')).toBeTruthy();
    expect(identityIssuerError('bad\rissuer')).toBeTruthy();

    expect(identitySubjectError('')).toBeTruthy();
    expect(identitySubjectError('s'.repeat(255))).toBeUndefined();
    expect(identitySubjectError('s'.repeat(256))).toMatch(/255/);
    expect(identitySubjectError('sub\tject')).toBeTruthy();

    expect(
      buildCreateIdentityBindingRequest({
        issuer: '  https://idp.example.com  ',
        subject: '  sub-1  ',
      }),
    ).toEqual({
      issuer: 'https://idp.example.com',
      subject: 'sub-1',
    });
  });
});
