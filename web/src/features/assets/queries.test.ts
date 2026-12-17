import { describe, expect, it } from 'vitest';
import {
  assetListQueryKey,
  channelCredentialsQueryKey,
  enabledAssetsQueryKey,
  enabledChannelOptionsQueryKey,
} from './queries';

describe('asset query keys', () => {
  it('does not share cache between paginated lists and aggregated form options', () => {
    expect(enabledAssetsQueryKey('provider')).not.toEqual(
      assetListQueryKey('provider', { page: 1, page_size: 100 }),
    );
    expect(enabledAssetsQueryKey('provider')).toContain('enabled-options');
  });

  it('keeps channel credential and enabled channel option queries under the assets root', () => {
    expect(channelCredentialsQueryKey('channel-1')).toEqual([
      'admin',
      'assets',
      'channel-credentials',
      'channel-1',
    ]);
    expect(enabledChannelOptionsQueryKey()).toContain(
      'enabled-channel-options',
    );
  });
});
