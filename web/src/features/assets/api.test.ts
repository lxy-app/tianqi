import { describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import {
  createChannelCredential,
  disableChannelCredential,
  discoverChannelModels,
  listChannelCredentials,
  rotateChannelCredential,
} from './api';

function stubFetch(body: unknown = {}) {
  const fetchMock = vi.fn().mockResolvedValue(jsonResponse(body));
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

describe('assets api channel endpoints', () => {
  it('discovers models through the channel model-discovery path without a request body', async () => {
    const fetchMock = stubFetch({
      channel_id: 'channel-1',
      protocol: 'anthropic_messages',
      items: [],
      truncated: false,
      fetched_at: '2026-12-12T00:00:00Z',
    });

    await discoverChannelModels('channel-1');

    const call = fetchMock.mock.calls[0] as unknown as [string, RequestInit];
    expect(call[0]).toBe('/api/admin/v1/channels/channel-1/model-discovery');
    expect(call[1]).toMatchObject({
      method: 'POST',
      credentials: 'same-origin',
    });
    expect(call[1].body).toBeUndefined();
  });

  it('uses channel credential endpoints with write-only api_key request bodies', async () => {
    const listFetch = stubFetch({ items: [] });
    await listChannelCredentials('channel-1');
    expect(listFetch).toHaveBeenCalledWith(
      '/api/admin/v1/channels/channel-1/credentials',
      expect.objectContaining({ credentials: 'same-origin' }),
    );

    const createFetch = stubFetch({ credential: {}, changed: true });
    await createChannelCredential('channel-1', {
      label: 'seat-01',
      api_key: 'sk-create',
    });
    expect(createFetch).toHaveBeenCalledWith(
      '/api/admin/v1/channels/channel-1/credentials',
      expect.objectContaining({
        method: 'POST',
        body: JSON.stringify({ label: 'seat-01', api_key: 'sk-create' }),
      }),
    );

    const rotateFetch = stubFetch({ credential: {}, changed: true });
    await rotateChannelCredential('channel-1', 'credential-1', {
      api_key: 'sk-rotate',
    });
    expect(rotateFetch).toHaveBeenCalledWith(
      '/api/admin/v1/channels/channel-1/credentials/credential-1/rotate',
      expect.objectContaining({
        method: 'POST',
        body: JSON.stringify({ api_key: 'sk-rotate' }),
      }),
    );

    const disableFetch = stubFetch({ credential: {}, changed: true });
    await disableChannelCredential('channel-1', 'credential-1');
    const disableCall = disableFetch.mock.calls[0] as unknown as [
      string,
      RequestInit,
    ];
    expect(disableCall[0]).toBe(
      '/api/admin/v1/channels/channel-1/credentials/credential-1/disable',
    );
    expect(disableCall[1]).toMatchObject({
      method: 'POST',
      credentials: 'same-origin',
    });
    expect(disableCall[1].body).toBeUndefined();
  });
});