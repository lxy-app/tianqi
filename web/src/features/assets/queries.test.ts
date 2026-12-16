import { describe, expect, it } from 'vitest';
import { assetListQueryKey, publishedAssetsQueryKey } from './queries';

describe('asset query keys', () => {
  it('does not share cache between paginated lists and aggregated form options', () => {
    expect(publishedAssetsQueryKey('provider')).not.toEqual(
      assetListQueryKey('provider', { page: 1, page_size: 100 }),
    );
    expect(publishedAssetsQueryKey('provider')).toContain('published-options');
  });
});
