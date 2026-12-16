import { fireEvent, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { AuditEventsPage } from './AuditEventsPage';
import type { AuditEventsResponse } from './api';

const event = {
  id: 'event-1',
  event_type: 'user.status.updated',
  actor_user_id: 'actor-1',
  subject_user_id: 'user-1',
  result: 'success',
  request_id: 'request-1',
  occurred_at: '2026-12-12T01:30:00Z',
  details: { status: 'disabled' },
};

const response: AuditEventsResponse = {
  items: [event],
  page: 1,
  page_size: 20,
  total: 1,
};

describe('AuditEventsPage', () => {
  it('queries audit events by user and actor without dropping either filter', async () => {
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(jsonResponse(response))
      .mockResolvedValueOnce(jsonResponse({ ...response, items: [], total: 0 }));
    vi.stubGlobal('fetch', fetchMock);
    renderWithProviders(<AuditEventsPage />);

    expect(await screen.findByText('user.status.updated')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('用户 ID'), {
      target: { value: ' user-1 ' },
    });
    fireEvent.change(screen.getByLabelText('操作者 ID'), {
      target: { value: ' actor-1 ' },
    });
    fireEvent.click(screen.getByRole('button', { name: /查\s*询/ }));

    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledTimes(2);
    });
    const url = new URL(String(fetchMock.mock.calls[1][0]), 'http://localhost');
    expect(url.pathname).toBe('/api/admin/v1/audit-events');
    expect(url.searchParams.get('user_id')).toBe('user-1');
    expect(url.searchParams.get('actor_id')).toBe('actor-1');
    expect(url.searchParams.get('page')).toBe('1');
  }, 15000);
});
