import type { components } from '../../shared/api/generated';

export type Role = components['schemas']['ManagementRoleDto'];
export type UserStatus = components['schemas']['UserStatusDto'];
export type SessionUser = Pick<
  components['schemas']['UserResponse'],
  'id' | 'subject' | 'email' | 'display_name' | 'status' | 'roles' | 'last_login_at'
>;
export interface Session {
  user: SessionUser;
  expires_at: string;
}
