import { apiFetch } from '../../shared/api/client';
import type { Overview } from './types';

export function getOverview() {
  return apiFetch<Overview>('/overview');
}
