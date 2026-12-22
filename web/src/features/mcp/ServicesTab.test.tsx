import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { ServicesTab } from './ServicesTab';
import type {
  McpService,
  McpServiceVersion,
  McpTool,
} from './types';

const tool: McpTool = {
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
      description: 'Query invoices',
      input_schema: {},
      effect: 'read',
      risk_level: 'low',
      rest_operation_id: 'operation-1',
      timeout_seconds: 30,
      created_at: '2026-12-18T00:00:00Z',
      published_at: '2026-12-18T00:00:00Z',
    },
  ],
};

function serviceVersion(
  serviceId: string,
  overrides: Partial<McpServiceVersion> = {},
): McpServiceVersion {
  return {
    id: 'service-version-1',
    service_id: serviceId,
    version: 1,
    created_at: '2026-12-18T00:00:00Z',
    published_at: null,
    retired_at: null,
    tools: [
      {
        tool_id: 'tool-1',
        tool_version_id: 'version-1',
        public_name: 'invoice.query',
        position: 0,
      },
    ],
    ...overrides,
  };
}

function stubServicesFetch() {
  let services: McpService[] = [
    {
      id: 'service-1',
      name: 'erp',
      disabled: false,
      current_release_id: null,
      created_at: '2026-12-18T00:00:00Z',
      updated_at: '2026-12-18T00:00:00Z',
      versions: [],
    },
  ];
  const fetchMock = vi.fn(
    async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (url === '/api/admin/v1/mcp/tools' && method === 'GET') {
        return jsonResponse({ items: [tool] });
      }
      if (url === '/api/admin/v1/mcp/services' && method === 'GET') {
        return jsonResponse({ items: services });
      }
      const createVersionMatch =
        /\/api\/admin\/v1\/mcp\/services\/([^/]+)\/versions$/.exec(url);
      if (createVersionMatch && method === 'POST') {
        const serviceId = decodeURIComponent(createVersionMatch[1]);
        const body = JSON.parse(String(init?.body)) as {
          tools: Array<{ tool_version_id: string; public_name: string }>;
        };
        const created = serviceVersion(serviceId, {
          tools: body.tools.map((exposure, index) => ({
            tool_id: 'tool-1',
            tool_version_id: exposure.tool_version_id,
            public_name: exposure.public_name,
            position: index,
          })),
        });
        services = services.map((service) =>
          service.id === serviceId
            ? { ...service, versions: [...service.versions, created] }
            : service,
        );
        return jsonResponse(created);
      }
      const publishMatch =
        /\/api\/admin\/v1\/mcp\/services\/([^/]+)\/versions\/(\d+)\/publish$/.exec(
          url,
        );
      if (publishMatch && method === 'POST') {
        const serviceId = decodeURIComponent(publishMatch[1]);
        const versionNumber = Number(publishMatch[2]);
        const service = services.find(
          (candidate) => candidate.id === serviceId,
        );
        if (!service) throw new Error('missing service');
        const target = service.versions.find(
          (candidate) => candidate.version === versionNumber,
        );
        if (!target) throw new Error('missing service version');
        const updatedVersions = service.versions.map((candidate) => {
          if (candidate.id === target.id) {
            return {
              ...candidate,
              published_at:
                candidate.published_at ?? '2026-12-18T00:00:00Z',
              retired_at: null,
            };
          }
          if (candidate.id === service.current_release_id) {
            return { ...candidate, retired_at: '2026-12-18T00:00:00Z' };
          }
          return candidate;
        });
        const updated: McpService = {
          ...service,
          current_release_id: target.id,
          versions: updatedVersions,
        };
        services = services.map((candidate) =>
          candidate.id === serviceId ? updated : candidate,
        );
        return jsonResponse(updated);
      }
      throw new Error(`Unexpected fetch ${method} ${url}`);
    },
  );
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

describe('ServicesTab', () => {
  it('creates a service version from a published tool and publishes the current Release', async () => {
    const user = userEvent.setup();
    const fetchMock = stubServicesFetch();
    renderWithProviders(<ServicesTab canWrite />);

    expect(await screen.findByText('erp')).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '为服务 erp 新增版本' }),
    ).toBeInTheDocument();
    await user.click(
      screen.getByRole('button', { name: '为服务 erp 新增版本' }),
    );
    const versionDialog = await screen.findByRole('dialog', {
      name: '新增服务版本 · erp',
    });
    await user.click(
      within(versionDialog).getByLabelText('工具版本 1'),
    );
    await user.click(await screen.findByText('invoice.query @v1'));
    expect(
      within(versionDialog).getByLabelText('公开工具名 1'),
    ).toHaveValue('invoice.query');
    await user.click(
      within(versionDialog).getByRole('button', { name: '创建草稿版本' }),
    );

    expect(await screen.findByText('草稿')).toBeInTheDocument();
    const createVersionCall = fetchMock.mock.calls.find(
      ([url, init]) =>
        String(url).endsWith('/services/service-1/versions') &&
        init?.method === 'POST',
    );
    expect(createVersionCall).toBeDefined();
    expect(JSON.parse(String(createVersionCall?.[1]?.body))).toEqual({
      tools: [
        { tool_version_id: 'version-1', public_name: 'invoice.query' },
      ],
    });

    await user.click(
      screen.getByRole('button', { name: '发布 erp v1' }),
    );
    const publishDialog = await screen.findByRole('dialog', {
      name: '确认切换 MCP 服务 Release',
    });
    await user.click(
      within(publishDialog).getByRole('button', { name: '设为当前发布' }),
    );
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', {
          name: '确认切换 MCP 服务 Release',
        }),
      ).not.toBeInTheDocument(),
    );
    expect(await screen.findByText('当前发布 v1')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '发布 erp v1' }),
    ).not.toBeInTheDocument();
  });

  it('hides writes for read-only roles', async () => {
    stubServicesFetch();
    renderWithProviders(<ServicesTab canWrite={false} />);

    expect(await screen.findByText('erp')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '为服务 erp 新增版本' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '新增服务' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '禁用服务 erp' }),
    ).not.toBeInTheDocument();
  });
});
