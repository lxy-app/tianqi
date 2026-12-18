import { describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import {
  getTenantApiKeyPolicy,
  listGroups,
  replaceGroupModels,
  setTenantApiKeyPolicy,
} from './api';

function stubFetch(body: unknown) {
  const fetchMock = vi.fn().mockResolvedValue(jsonResponse(body));
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

describe('governance api', () => {
  it('reads and writes the tenant policy with the generated contract shape', async () => {
    const getFetch = stubFetch({ enabled: true });
    await getTenantApiKeyPolicy();
    expect(getFetch).toHaveBeenCalledWith(
      '/api/admin/v1/tenant/api-key-policy',
      expect.objectContaining({ credentials: 'same-origin' }),
    );

    const putFetch = stubFetch({ enabled: false });
    await setTenantApiKeyPolicy(false);
    expect(putFetch).toHaveBeenCalledWith(
      '/api/admin/v1/tenant/api-key-policy',
      expect.objectContaining({
        method: 'PUT',
        credentials: 'same-origin',
        body: JSON.stringify({ enabled: false }),
      }),
    );
  });

  it('lists groups and sends the complete model grant replacement', async () => {
    const listFetch = stubFetch({ items: [] });
    await listGroups();
    expect(listFetch).toHaveBeenCalledWith(
      '/api/admin/v1/groups',
      expect.objectContaining({ credentials: 'same-origin' }),
    );

    const putFetch = stubFetch({
      id: 'group/1',
      name: 'finance',
      model_ids: ['model-2', 'model-1'],
    });
    await replaceGroupModels('group/1', ['model-2', 'model-1']);
    expect(putFetch).toHaveBeenCalledWith(
      '/api/admin/v1/groups/group%2F1/model-grants',
      expect.objectContaining({
        method: 'PUT',
        credentials: 'same-origin',
        body: JSON.stringify({ model_ids: ['model-2', 'model-1'] }),
      }),
    );
  });
});
