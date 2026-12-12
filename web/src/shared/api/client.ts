import { ApiError } from './errors';
import { redirectToLogin } from './navigation';

const ADMIN_API_BASE = '/api/admin/v1';

interface ErrorEnvelope {
  error?: {
    code?: string;
    message?: string;
  };
}

export async function sameOriginFetch<T>(
  path: string,
  init?: RequestInit,
): Promise<T> {
  const headers = new Headers(init?.headers);
  if (!headers.has('Accept')) {
    headers.set('Accept', 'application/json');
  }

  const response = await fetch(path, {
    ...init,
    headers,
    credentials: 'same-origin',
  });

  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as ErrorEnvelope | null;

    if (response.status === 401) {
      redirectToLogin();
    }

    throw new ApiError(
      body?.error?.message ?? `请求失败（HTTP ${response.status}）`,
      response.status,
      body?.error?.code ?? 'http_error',
    );
  }

  if (response.status === 204) {
    return undefined as T;
  }

  return (await response.json()) as T;
}

export function apiFetch<T>(path: string, init?: RequestInit): Promise<T> {
  return sameOriginFetch(`${ADMIN_API_BASE}${path}`, init);
}
