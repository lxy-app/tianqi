import type {
  McpPolicyAction,
  McpPolicyEffect,
  McpPolicyRule,
  McpRestApi,
  McpRestOperation,
  McpTool,
  McpToolVersion,
} from './types';

const MCP_NAME_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$/;
const MCP_PARAMETER_PATTERN = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/;
const PATH_PARAMETER_PATTERN = /\{([A-Za-z_][A-Za-z0-9_]*)\}/g;

export const EMPTY_TOOL_SCHEMA_TEXT = JSON.stringify(
  {
    type: 'object',
    properties: {},
    required: [],
    additionalProperties: false,
  },
  null,
  2,
);

export interface OperationChoice {
  value: string;
  label: string;
  apiName: string;
  operation: McpRestOperation;
}

export interface ToolVersionChoice {
  value: string;
  label: string;
  tool: McpTool;
  version: McpToolVersion;
}

export interface PolicyRuleDraft {
  key: string;
  group_id: string;
  service_id: string;
  action: McpPolicyAction;
  effect: McpPolicyEffect;
  tool_version_id: string | null;
}

export function mcpNameError(value: string): string | undefined {
  const name = value.trim();
  if (!name) return '请输入名称。';
  if (!MCP_NAME_PATTERN.test(name)) {
    return '名称须以字母或数字开头，只能包含字母、数字、点、下划线和连字符，最长 100 个字符。';
  }
  return undefined;
}

export function mcpBaseUrlError(value: string): string | undefined {
  const input = value.trim();
  if (!input) return '请输入 Base URL。';
  let url: URL;
  try {
    url = new URL(input);
  } catch {
    return '请输入合法的 HTTP/HTTPS URL。';
  }
  if (url.protocol !== 'http:' && url.protocol !== 'https:') {
    return 'Base URL 只支持 HTTP 或 HTTPS。';
  }
  if (url.username || url.password) {
    return 'Base URL 不能包含用户信息。';
  }
  if (url.search || url.hash) {
    return 'Base URL 不能包含查询参数或片段。';
  }
  return undefined;
}

export function mcpOperationPathError(value: string): string | undefined {
  const path = value.trim();
  if (!path) return '请输入 Path 模板。';
  if (!path.startsWith('/')) return 'Path 模板必须以 / 开头。';
  if (path.length > 1 && path.endsWith('/')) {
    return 'Path 模板不能以 / 结尾（根路径除外）。';
  }
  return undefined;
}

export function mcpQueryParameterError(values: string[]): string | undefined {
  const names = values.map((value) => value.trim()).filter(Boolean);
  if (names.length !== values.length) {
    return 'Query 参数名不能为空。';
  }
  if (names.some((name) => !MCP_PARAMETER_PATTERN.test(name))) {
    return 'Query 参数名须以字母或下划线开头，只能包含字母、数字和下划线，最长 64 个字符。';
  }
  if (new Set(names).size !== names.length) {
    return 'Query 参数名不能重复。';
  }
  return undefined;
}

export function operationChoices(apis: McpRestApi[]): OperationChoice[] {
  return apis.flatMap((api) =>
    api.operations.map((operation) => ({
      value: operation.id,
      label: `${api.name} / ${operation.name}（${operation.method} ${operation.path_template}）`,
      apiName: api.name,
      operation,
    })),
  );
}

export function pathParameterNames(pathTemplate: string): string[] {
  return [...pathTemplate.matchAll(PATH_PARAMETER_PATTERN)].map(
    (match) => match[1],
  );
}

export function buildSchemaTemplate(operation: McpRestOperation) {
  const pathParameters = [...new Set(pathParameterNames(operation.path_template))];
  const queryParameters = [...new Set(operation.query_parameters ?? [])];
  const properties = Object.fromEntries(
    [...new Set([...pathParameters, ...queryParameters])].map((name) => [
      name,
      { type: 'string' },
    ]),
  );
  return {
    type: 'object',
    properties,
    required: pathParameters,
    additionalProperties: false,
  };
}

export function formatSchemaTemplate(operation: McpRestOperation) {
  return JSON.stringify(buildSchemaTemplate(operation), null, 2);
}

export function toolVersionChoices(tools: McpTool[]): ToolVersionChoice[] {
  return tools.flatMap((tool) =>
    tool.versions.map((version) => ({
      value: version.id,
      label: `${tool.name} @v${version.version}${toolVersionSuffix(tool, version)}`,
      tool,
      version,
    })),
  );
}

export function publishedToolVersionChoices(
  tools: McpTool[],
): ToolVersionChoice[] {
  return toolVersionChoices(tools).filter(
    (choice) => !choice.tool.disabled && choice.version.published_at != null,
  );
}

export function toolVersionLabel(tools: McpTool[], versionId: string) {
  const choice = toolVersionChoices(tools).find(
    (candidate) => candidate.value === versionId,
  );
  return choice ? choice.label : `${versionId}（目录中不存在）`;
}

function toolVersionSuffix(tool: McpTool, version: McpToolVersion) {
  const suffixes: string[] = [];
  if (version.published_at == null) suffixes.push('草稿');
  if (tool.disabled) suffixes.push('工具已禁用');
  return suffixes.length > 0 ? `（${suffixes.join('，')}）` : '';
}

export function toPolicyRuleDraft(
  rule: McpPolicyRule,
  key: string,
): PolicyRuleDraft {
  return {
    key,
    group_id: rule.group_id,
    service_id: rule.service_id,
    action: rule.action,
    effect: rule.effect,
    tool_version_id: rule.tool_version_id ?? null,
  };
}

export function policyRuleValidationError(
  rules: PolicyRuleDraft[],
): string | undefined {
  const seen = new Set<string>();
  for (const [index, rule] of rules.entries()) {
    if (!rule.group_id) return `第 ${index + 1} 条规则必须选择用户组。`;
    if (!rule.service_id) return `第 ${index + 1} 条规则必须选择服务。`;
    if (rule.action !== 'service.use' && !rule.tool_version_id) {
      return `第 ${index + 1} 条规则必须选择工具版本。`;
    }
    const toolVersionId =
      rule.action === 'service.use' ? '' : (rule.tool_version_id ?? '');
    const signature = `${rule.group_id}|${rule.service_id}|${rule.action}|${toolVersionId}`;
    if (seen.has(signature)) {
      return `第 ${index + 1} 条规则与前面的授权元组重复。`;
    }
    seen.add(signature);
  }
  return undefined;
}

export function toPolicyRule(rule: PolicyRuleDraft): McpPolicyRule {
  return {
    group_id: rule.group_id,
    service_id: rule.service_id,
    action: rule.action,
    effect: rule.effect,
    tool_version_id:
      rule.action === 'service.use' ? null : rule.tool_version_id,
  };
}
