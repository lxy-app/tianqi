import type { RouteObject } from 'react-router-dom';

export const mcpRoutes: RouteObject = {
  path: 'mcp',
  lazy: async () => {
    const { McpPage } = await import('./McpPage');
    return { Component: McpPage };
  },
};
