import { describe, expect, it } from 'vitest';
import {
  buildSchemaTemplate,
  formatSchemaTemplate,
  mcpNameError,
  mcpQueryParameterError,
  pathParameterNames,
  policyRuleValidationError,
  publishedToolVersionChoices,
  toPolicyRule,
  toolVersionLabel,
  toPolicyRuleDraft,
} from './form';
import type { McpRestOperation, McpTool } from './types';

const operation: McpRestOperation = {
  id: 'operation-1',
  rest_api_id: 'api-1',
  name: 'invoice.get',
  method: 'GET',
  path_template: '/invoices/{id}',
  query_parameters: ['status', 'include'],
  disabled: false,
  created_at: '2026-12-18T00:00:00Z',
};

const tools: McpTool[] = [
  {
    id: 'tool-1',
    name: 'invoice.query',
    disabled: false,
    created_at: '2026-12-18T00:00:00Z',
    updated_at: '2026-12-18T00:00:00Z',
    versions: [
      {
        id: 'version-1',
        tool_id: 'tool-1',
        version: 1,
        input_schema: {},
        effect: 'read',
        risk_level: 'low',
        rest_operation_id: 'operation-1',
        timeout_seconds: 30,
        created_at: '2026-12-18T00:00:00Z',
        published_at: '2026-12-18T00:00:00Z',
      },
      {
        id: 'version-2',
        tool_id: 'tool-1',
        version: 2,
        input_schema: {},
        effect: 'read',
        risk_level: 'low',
        rest_operation_id: 'operation-1',
        timeout_seconds: 30,
        created_at: '2026-12-18T00:00:00Z',
        published_at: null,
      },
    ],
  },
  {
    id: 'tool-disabled',
    name: 'invoice.disabled',
    disabled: true,
    created_at: '2026-12-18T00:00:00Z',
    updated_at: '2026-12-18T00:00:00Z',
    versions: [
      {
        id: 'version-disabled',
        tool_id: 'tool-disabled',
        version: 1,
        input_schema: {},
        effect: 'read',
        risk_level: 'low',
        rest_operation_id: 'operation-1',
        timeout_seconds: 30,
        created_at: '2026-12-18T00:00:00Z',
        published_at: '2026-12-18T00:00:00Z',
      },
    ],
  },
];

describe('mcp forms', () => {
  it('builds a binding-compatible schema template from the fixed operation', () => {
    expect(pathParameterNames(operation.path_template)).toEqual(['id']);
    expect(buildSchemaTemplate(operation)).toEqual({
      type: 'object',
      properties: {
        id: { type: 'string' },
        status: { type: 'string' },
        include: { type: 'string' },
      },
      required: ['id'],
      additionalProperties: false,
    });
    expect(JSON.parse(formatSchemaTemplate(operation))).toEqual(
      buildSchemaTemplate(operation),
    );
  });

  it('validates names, URL-safe names and query parameter names locally', () => {
    expect(mcpNameError('invoice.query')).toBeUndefined();
    expect(mcpNameError('')).toContain('请输入名称');
    expect(mcpNameError('../escape')).toBeDefined();
    expect(mcpNameError('has space')).toBeDefined();
    expect(mcpQueryParameterError(['status', 'include'])).toBeUndefined();
    expect(mcpQueryParameterError(['status', 'status'])).toContain('重复');
    expect(mcpQueryParameterError(['1status'])).toBeDefined();
    expect(mcpQueryParameterError(['status', ''])).toContain('不能为空');
  });

  it('labels tool versions and only offers published enabled versions for services', () => {
    expect(toolVersionLabel(tools, 'version-1')).toBe('invoice.query @v1');
    expect(toolVersionLabel(tools, 'version-2')).toBe(
      'invoice.query @v2（草稿）',
    );
    expect(toolVersionLabel(tools, 'missing')).toContain('目录中不存在');
    expect(publishedToolVersionChoices(tools).map((choice) => choice.value)).toEqual([
      'version-1',
    ]);
  });

  it('validates policy tuples and strips tool versions for service.use', () => {
    expect(
      policyRuleValidationError([
        {
          key: 'rule-1',
          group_id: 'group-1',
          service_id: 'service-1',
          action: 'service.use',
          effect: 'allow',
          tool_version_id: null,
        },
      ]),
    ).toBeUndefined();
    expect(
      policyRuleValidationError([
        {
          key: 'rule-1',
          group_id: 'group-1',
          service_id: 'service-1',
          action: 'tool.invoke',
          effect: 'allow',
          tool_version_id: null,
        },
      ]),
    ).toContain('必须选择工具版本');
    expect(
      policyRuleValidationError([
        {
          key: 'rule-1',
          group_id: 'group-1',
          service_id: 'service-1',
          action: 'tool.discover',
          effect: 'allow',
          tool_version_id: 'version-1',
        },
        {
          key: 'rule-2',
          group_id: 'group-1',
          service_id: 'service-1',
          action: 'tool.discover',
          effect: 'deny',
          tool_version_id: 'version-1',
        },
      ]),
    ).toContain('重复');
    expect(
      toPolicyRule(
        toPolicyRuleDraft(
          {
            group_id: 'group-1',
            service_id: 'service-1',
            action: 'service.use',
            effect: 'allow',
            tool_version_id: null,
          },
          'rule-1',
        ),
      ),
    ).toMatchObject({ tool_version_id: null });
  });
});
