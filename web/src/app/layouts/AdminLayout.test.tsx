import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionContext } from '../../features/auth/session-context';
import type { Session } from '../../features/auth/types';
import { redirectToLogin } from '../../shared/api/navigation';
import { emptyResponse, jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { setMockViewportWidth } from '../../test/setup';
import { AdminLayout } from './AdminLayout';

vi.mock('../../shared/api/navigation', async (importOriginal) => {
  const actual =
    await importOriginal<typeof import('../../shared/api/navigation')>();
  return { ...actual, redirectToLogin: vi.fn() };
});

const sidebarStorageKey = 'tianqi.admin.sidebar.collapsed';

const session: Session = {
  user: {
    id: 'user-1',
    subject: 'subject-1',
    email: 'admin@example.com',
    display_name: '当前管理员',
    status: 'active',
    roles: ['platform_admin'],
    last_login_at: null,
  },
  expires_at: '2026-12-12T02:00:00Z',
};

function renderLayout(
  initialPath = '/admin/overview',
  roles: Session['user']['roles'] = ['platform_admin'],
) {
  const currentSession: Session = {
    ...session,
    user: { ...session.user, roles },
  };
  return renderWithProviders(
    <SessionContext.Provider value={currentSession}>
      <MemoryRouter initialEntries={[initialPath]}>
        <Routes>
          <Route element={<AdminLayout />}>
            <Route
              path="/admin/overview"
              element={<div>概览内容</div>}
            />
            <Route path="/admin/assets" element={<div>资产列表内容</div>} />
            <Route
              path="/admin/assets/:kind/:id"
              element={<div>资产详情内容</div>}
            />
            <Route path="/admin/users" element={<div>用户列表内容</div>} />
            <Route path="/admin/tenants" element={<div>租户列表内容</div>} />
            <Route
              path="/admin/tenants/:tenantId"
              element={<div>租户详情内容</div>}
            />
            <Route path="/admin/mcp" element={<div>MCP 内容</div>} />
            <Route
              path="/admin/users/:id"
              element={<div>用户详情内容</div>}
            />
            <Route
              path="/admin/audit-events"
              element={<div>审计内容</div>}
            />
            <Route path="/admin/groups" element={<div>分组列表内容</div>} />
            <Route
              path="/admin/groups/:groupId"
              element={<div>分组详情内容</div>}
            />
          </Route>
        </Routes>
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

describe('AdminLayout', () => {
  beforeEach(() => {
    window.localStorage.clear();
    vi.clearAllMocks();
    setMockViewportWidth(1280);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('collapses to an accessible icon navigation and expands with the keyboard', async () => {
    const user = userEvent.setup();
    renderLayout();

    const collapseButton = screen.getByRole('button', { name: '收起侧边栏' });
    expect(collapseButton).toHaveAttribute('aria-expanded', 'true');
    expect(collapseButton).toHaveAttribute(
      'aria-controls',
      'admin-desktop-navigation',
    );
    expect(document.getElementById('admin-desktop-navigation')).toHaveStyle(
      'width: 224px',
    );
    expect(
      screen.getByRole('menuitem', { name: '运行概览' }),
    ).toHaveAttribute('aria-current', 'page');

    await user.click(collapseButton);

    const expandButton = screen.getByRole('button', { name: '展开侧边栏' });
    expect(expandButton).toHaveAttribute('aria-expanded', 'false');
    expect(document.getElementById('admin-desktop-navigation')).toHaveStyle(
      'width: 64px',
    );
    expect(window.localStorage.getItem(sidebarStorageKey)).toBe('true');

    const usersMenuItem = screen.getByRole('menuitem', { name: '用户管理' });
    await user.hover(usersMenuItem);
    expect(
      await screen.findByRole('tooltip', { name: '用户管理' }),
    ).toBeInTheDocument();
    await user.click(usersMenuItem);

    expect(await screen.findByText('用户列表内容')).toBeInTheDocument();
    expect(usersMenuItem).toHaveAttribute('aria-current', 'page');
    expect(screen.queryByText('概览内容')).not.toBeInTheDocument();

    expandButton.focus();
    await user.keyboard(' ');

    expect(
      screen.getByRole('button', { name: '收起侧边栏' }),
    ).toHaveAttribute('aria-expanded', 'true');
    expect(window.localStorage.getItem(sidebarStorageKey)).toBe('false');
  });

  it('mounts the collapse handle on the sidebar rail instead of the header', () => {
    renderLayout();

    const handle = screen.getByRole('button', { name: '收起侧边栏' });
    const header = screen.getByRole('banner');

    expect(handle).toHaveClass('admin-sider-handle');
    expect(handle.parentElement).toContainElement(
      document.getElementById('admin-desktop-navigation'),
    );
    expect(header).not.toContainElement(handle);
    expect(
      within(header).queryByRole('button', { name: /侧边栏/ }),
    ).not.toBeInTheDocument();
  });

  it('owns content scrolling and resets it after pathname navigation', async () => {
    const user = userEvent.setup();
    renderLayout();

    const content = screen.getByRole('main', { name: '页面内容' });
    expect(content).toHaveClass('admin-content');
    expect(content).toHaveAttribute('tabindex', '0');
    expect(content.querySelector('.admin-content__inner')).toContainElement(
      screen.getByText('概览内容'),
    );
    expect(screen.getAllByRole('main')).toHaveLength(1);

    content.scrollTop = 320;
    document.documentElement.scrollTop = 120;
    await user.click(screen.getByRole('menuitem', { name: '用户管理' }));

    expect(await screen.findByText('用户列表内容')).toBeInTheDocument();
    expect(content.scrollTop).toBe(0);
    expect(document.documentElement.scrollTop).toBe(0);
    expect(content).not.toContainElement(screen.getByRole('banner'));
    expect(content).not.toContainElement(
      document.getElementById('admin-desktop-navigation'),
    );
  });

  it('restores the desktop preference after remounting', async () => {
    const user = userEvent.setup();
    const firstRender = renderLayout();

    await user.click(screen.getByRole('button', { name: '收起侧边栏' }));
    firstRender.unmount();
    renderLayout();

    expect(
      screen.getByRole('button', { name: '展开侧边栏' }),
    ).toHaveAttribute('aria-expanded', 'false');
    expect(document.getElementById('admin-desktop-navigation')).toHaveStyle(
      'width: 64px',
    );
  });

  it('migrates legacy Tianqu browser preferences to Tianqi keys', () => {
    window.localStorage.setItem('tianqu.theme', 'dark');
    window.localStorage.setItem('tianqu.admin.sidebar.collapsed', 'true');
    renderLayout();

    expect(window.localStorage.getItem('tianqi.theme')).toBe('dark');
    expect(window.localStorage.getItem(sidebarStorageKey)).toBe('true');
    expect(window.localStorage.getItem('tianqu.theme')).toBeNull();
    expect(
      window.localStorage.getItem('tianqu.admin.sidebar.collapsed'),
    ).toBeNull();
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(
      screen.getByRole('button', { name: '展开侧边栏' }),
    ).toHaveAttribute('aria-expanded', 'false');
  });

  it.each(['invalid', '1', 'TRUE'])(
    'falls back to expanded navigation for the invalid stored value %s',
    (value) => {
      window.localStorage.setItem(sidebarStorageKey, value);
      renderLayout();

      expect(
        screen.getByRole('button', { name: '收起侧边栏' }),
      ).toHaveAttribute('aria-expanded', 'true');
      expect(document.getElementById('admin-desktop-navigation')).toHaveStyle(
        'width: 224px',
      );
    },
  );

  it('keeps navigation usable when local storage is unavailable', async () => {
    const user = userEvent.setup();
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new DOMException('Storage is blocked', 'SecurityError');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new DOMException('Storage is blocked', 'SecurityError');
    });
    renderLayout();

    await user.click(screen.getByRole('button', { name: '收起侧边栏' }));

    expect(
      screen.getByRole('button', { name: '展开侧边栏' }),
    ).toHaveAttribute('aria-expanded', 'false');
    expect(screen.getByRole('menuitem', { name: '运行概览' })).toHaveAttribute(
      'aria-current',
      'page',
    );
  });

  it('keeps asset list and detail routes selected under model assets', () => {
    const listRender = renderLayout('/admin/assets');
    expect(screen.getByRole('heading', { name: '模型' })).toBeVisible();
    expect(screen.getByRole('menuitem', { name: '模型' })).toHaveAttribute(
      'aria-current',
      'page',
    );
    listRender.unmount();

    renderLayout('/admin/assets/provider/provider-1');
    expect(screen.getByRole('heading', { name: '资产详情' })).toBeVisible();
    expect(screen.getByText('资产详情内容')).toBeInTheDocument();
    expect(
      screen.getByRole('menuitem', { name: '模型供应商' }),
    ).toHaveAttribute('aria-current', 'page');
  });

  it('selects the channel tab and navigation state for channel routes', () => {
    const listRender = renderLayout('/admin/assets?tab=channel');
    expect(screen.getByRole('heading', { name: '渠道' })).toBeVisible();
    expect(screen.getByRole('menuitem', { name: '渠道' })).toHaveAttribute(
      'aria-current',
      'page',
    );
    listRender.unmount();

    renderLayout('/admin/assets/channel/channel-1');
    expect(screen.getByRole('heading', { name: '资产详情' })).toBeVisible();
    expect(screen.getByText('资产详情内容')).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: '渠道' })).toHaveAttribute(
      'aria-current',
      'page',
    );
  });

  it('groups navigation by module and deep-links the provider tab', async () => {
    const user = userEvent.setup();
    renderLayout();
    expect(screen.getByTitle('运行观测')).toBeInTheDocument();
    expect(screen.getByTitle('模型接入')).toBeInTheDocument();
    expect(screen.getByTitle('MCP 接入')).toBeInTheDocument();
    expect(screen.getByTitle('系统管理')).toBeInTheDocument();

    await user.click(screen.getByRole('menuitem', { name: '模型供应商' }));
    expect(
      await screen.findByRole('heading', { name: '模型供应商' }),
    ).toBeVisible();
    expect(
      screen.getByRole('menuitem', { name: '模型供应商' }),
    ).toHaveAttribute('aria-current', 'page');
    expect(screen.getByText('资产列表内容')).toBeInTheDocument();
  });

  it('selects the MCP gateway under MCP access', () => {
    renderLayout('/admin/mcp');

    expect(screen.getByRole('heading', { name: 'MCP 网关' })).toBeVisible();
    expect(screen.getByText('MCP 内容')).toBeInTheDocument();
    expect(
      screen.getByRole('menuitem', { name: 'MCP 网关' }),
    ).toHaveAttribute('aria-current', 'page');
  });

  it('shows 分组管理 only to platform_admin and selects it on list and detail routes', async () => {
    const user = userEvent.setup();
    const overviewRender = renderLayout('/admin/overview', ['platform_admin']);
    const menuItem = screen.getByRole('menuitem', { name: '分组管理' });
    await user.click(menuItem);
    expect(await screen.findByText('分组列表内容')).toBeInTheDocument();
    expect(menuItem).toHaveAttribute('aria-current', 'page');
    overviewRender.unmount();

    const listRender = renderLayout('/admin/groups', ['platform_admin']);
    expect(screen.getByRole('heading', { name: '分组管理' })).toBeVisible();
    expect(screen.getByRole('menuitem', { name: '分组管理' })).toHaveAttribute(
      'aria-current',
      'page',
    );
    listRender.unmount();

    renderLayout('/admin/groups/group-123', ['platform_admin']);
    expect(screen.getByRole('heading', { name: '分组详情' })).toBeVisible();
    expect(screen.getByText('分组详情内容')).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: '分组管理' })).toHaveAttribute(
      'aria-current',
      'page',
    );
  });

  it.each([
    { label: 'viewer', roles: ['viewer'] as Session['user']['roles'] },
    { label: 'auditor', roles: ['auditor'] as Session['user']['roles'] },
  ])('hides 分组管理 from $label navigation', ({ roles }) => {
    renderLayout('/admin/overview', roles);
    expect(screen.queryByRole('menuitem', { name: '分组管理' })).toBeNull();
    expect(screen.getByRole('menuitem', { name: '用户管理' })).toBeInTheDocument();
  });

  it('keeps user detail routes selected under user management', () => {
    renderLayout('/admin/users/user-2');

    expect(screen.getByRole('heading', { name: '用户详情' })).toBeVisible();
    expect(screen.getByRole('menuitem', { name: '用户管理' })).toHaveAttribute(
      'aria-current',
      'page',
    );
  });

  it('selects tenant list and detail routes under tenant management', () => {
    const list = renderLayout('/admin/tenants');
    expect(screen.getByRole('heading', { name: '租户管理' })).toBeVisible();
    expect(screen.getByRole('menuitem', { name: '租户管理' })).toHaveAttribute(
      'aria-current',
      'page',
    );
    list.unmount();

    renderLayout('/admin/tenants/tenant-1');
    expect(screen.getByRole('heading', { name: '租户详情' })).toBeVisible();
    expect(screen.getByText('租户详情内容')).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: '租户管理' })).toHaveAttribute(
      'aria-current',
      'page',
    );
  });

  it('hides tenant administration from non-platform administrators', () => {
    renderLayout('/admin/overview', ['auditor', 'viewer']);
    expect(screen.queryByRole('menuitem', { name: '租户管理' })).toBeNull();
    expect(screen.queryByRole('menuitem', { name: '访问治理' })).toBeNull();
    expect(screen.getByRole('menuitem', { name: '用户管理' })).toBeVisible();
  });

  it('opens mobile navigation, moves focus inside, and closes after routing', async () => {
    const user = userEvent.setup();
    setMockViewportWidth(390);
    renderLayout();

    expect(document.getElementById('admin-desktop-navigation')).toBeNull();
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    const trigger = screen.getByRole('button', { name: '打开导航菜单' });
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    expect(trigger).toHaveAttribute(
      'aria-controls',
      'admin-mobile-navigation',
    );

    await user.click(trigger);

    const drawer = await screen.findByRole('dialog', { name: '导航菜单' });
    expect(trigger).toHaveAttribute('aria-expanded', 'true');
    await waitFor(() =>
      expect(drawer).toContainElement(
        document.activeElement as HTMLElement | null,
      ),
    );
    await user.click(within(drawer).getByRole('menuitem', { name: '用户管理' }));

    expect(await screen.findByText('用户列表内容')).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument(),
    );
    expect(trigger).toHaveAttribute('aria-expanded', 'false');
    await waitFor(() => expect(trigger).toHaveFocus());
  });

  it('closes mobile navigation with Escape, the mask, and the close button', async () => {
    const user = userEvent.setup();
    setMockViewportWidth(390);
    renderLayout();

    const trigger = screen.getByRole('button', { name: '打开导航菜单' });
    await user.click(trigger);
    await screen.findByRole('dialog', { name: '导航菜单' });
    await user.keyboard('{Escape}');
    await waitFor(() =>
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument(),
    );
    await waitFor(() => expect(trigger).toHaveFocus());

    await user.click(trigger);
    await screen.findByRole('dialog', { name: '导航菜单' });
    const mask = document.querySelector('.ant-drawer-mask');
    expect(mask).toBeInTheDocument();
    await user.click(mask as HTMLElement);
    await waitFor(() =>
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument(),
    );

    await user.click(trigger);
    const drawer = await screen.findByRole('dialog', { name: '导航菜单' });
    await user.click(
      within(drawer).getByRole('button', { name: '关闭导航菜单' }),
    );
    await waitFor(() =>
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument(),
    );
    expect(window.localStorage.getItem(sidebarStorageKey)).toBeNull();
  });

  it('isolates temporary mobile state from the persisted desktop preference', async () => {
    const user = userEvent.setup();
    window.localStorage.setItem(sidebarStorageKey, 'true');
    renderLayout();

    expect(screen.getByRole('button', { name: '展开侧边栏' })).toBeVisible();
    act(() => setMockViewportWidth(390));
    expect(screen.queryByRole('button', { name: '展开侧边栏' })).toBeNull();

    const trigger = screen.getByRole('button', { name: '打开导航菜单' });
    await user.click(trigger);
    await screen.findByRole('dialog', { name: '导航菜单' });
    expect(window.localStorage.getItem(sidebarStorageKey)).toBe('true');

    act(() => setMockViewportWidth(1280));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '展开侧边栏' })).toHaveAttribute(
      'aria-expanded',
      'false',
    );

    act(() => setMockViewportWidth(390));
    expect(
      screen.getByRole('button', { name: '打开导航菜单' }),
    ).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('switches between desktop and mobile navigation at exactly 992px', () => {
    setMockViewportWidth(992);
    renderLayout();

    expect(screen.getByRole('button', { name: '收起侧边栏' })).toBeVisible();
    act(() => setMockViewportWidth(991));
    expect(screen.getByRole('button', { name: '打开导航菜单' })).toBeVisible();
    expect(document.getElementById('admin-desktop-navigation')).toBeNull();

    act(() => setMockViewportWidth(992));
    expect(screen.getByRole('button', { name: '收起侧边栏' })).toBeVisible();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('shows the current user and logs out through a same-origin POST', async () => {
    const user = userEvent.setup();
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(emptyResponse()));
    window.localStorage.setItem(sidebarStorageKey, 'true');
    renderLayout();

    const identity = screen.getByRole('button', { name: '当前用户菜单' });
    expect(within(identity).getByText('当前管理员')).toBeInTheDocument();
    expect(within(identity).getByText('admin@example.com')).toBeInTheDocument();
    expect(identity.querySelector('.ant-avatar')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '登出' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '用户控制台' }),
    ).not.toBeInTheDocument();
    await user.click(identity);
    expect(
      await screen.findByRole('menuitem', { name: '用户控制台' }),
    ).toBeInTheDocument();
    await user.click(await screen.findByRole('menuitem', { name: '退出登录' }));

    expect(await vi.waitFor(() => expect(redirectToLogin).toHaveBeenCalled()));
    const [path, init] = vi.mocked(fetch).mock.calls[0];
    expect(path).toBe('/auth/logout');
    expect(init).toMatchObject({
      method: 'POST',
      credentials: 'same-origin',
    });
    expect(new Headers(init?.headers).has('Origin')).toBe(false);
    expect(window.localStorage.getItem(sidebarStorageKey)).toBe('true');
  });

  it('switches the brand logo and color theme together', async () => {
    const user = userEvent.setup();
    renderLayout();

    const brand = screen.getByLabelText('天启 AI 网关');
    expect(brand.querySelector('img')).toHaveAttribute(
      'src',
      '/Tianqi-Light.png',
    );

    await user.click(
      screen.getByRole('button', { name: '切换到暗黑主题' }),
    );

    expect(brand.querySelector('img')).toHaveAttribute(
      'src',
      '/Tianqi-Dark.png',
    );
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(window.localStorage.getItem('tianqi.theme')).toBe('dark');
    expect(
      screen.getByRole('button', { name: '切换到浅色主题' }),
    ).toBeInTheDocument();
  });

  it('does not report a successful logout when the backend rejects it', async () => {
    const user = userEvent.setup();
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse(
          { error: { code: 'logout_failed', message: 'Session is still valid.' } },
          500,
        ),
      ),
    );
    renderLayout();

    await user.click(screen.getByRole('button', { name: '当前用户菜单' }));
    await user.click(await screen.findByRole('menuitem', { name: '退出登录' }));

    expect(
      await screen.findByText('登出失败：Session is still valid.'),
    ).toBeInTheDocument();
    expect(redirectToLogin).not.toHaveBeenCalled();
  });
});
