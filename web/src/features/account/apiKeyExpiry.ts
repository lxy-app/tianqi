export interface ExpiryValue {
  toISOString: () => string;
}

export function expiryToRfc3339(
  expiry: ExpiryValue | null,
  now = Date.now(),
): { value: string | null; error?: string } {
  if (!expiry) return { value: null };
  try {
    const value = expiry.toISOString();
    if (!Number.isFinite(new Date(value).getTime())) {
      return { value: null, error: '请选择有效的过期时间。' };
    }
    if (new Date(value).getTime() <= now) {
      return { value: null, error: '过期时间必须晚于当前时间。' };
    }
    return { value };
  } catch {
    return { value: null, error: '请选择有效的过期时间。' };
  }
}
