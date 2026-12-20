import type { PropsWithChildren } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { App as AntdApp, ConfigProvider, theme as antdTheme } from 'antd';
import zhCN from 'antd/locale/zh_CN';
import { ApiError } from '../shared/api/errors';
import { ThemeProvider } from './theme';
import { useTheme } from './theme-context';

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      retry: (failureCount, error) => {
        if (
          error instanceof ApiError &&
          (error.status === 401 || error.status === 403)
        ) {
          return false;
        }
        return failureCount < 1;
      },
      refetchOnWindowFocus: false,
    },
  },
});

const lightTheme = {
  colorPrimary: '#1677ff',
  colorBgLayout: '#f5f7fb',
  colorBgContainer: '#ffffff',
  colorBgElevated: '#ffffff',
  colorBorderSecondary: '#edf0f5',
};

const darkTheme = {
  colorPrimary: '#3b82f6',
  colorBgLayout: '#0b1220',
  colorBgContainer: '#101a2c',
  colorBgElevated: '#152238',
  colorBorderSecondary: '#1f2c42',
};

function ThemedProviders({ children }: PropsWithChildren) {
  const { theme } = useTheme();
  const dark = theme === 'dark';

  return (
    <ConfigProvider
      locale={zhCN}
      theme={{
        algorithm: dark
          ? antdTheme.darkAlgorithm
          : antdTheme.defaultAlgorithm,
        token: {
          borderRadius: 8,
          ...(dark ? darkTheme : lightTheme),
        },
      }}
    >
      <AntdApp>
        <QueryClientProvider client={queryClient}>
          {children}
        </QueryClientProvider>
      </AntdApp>
    </ConfigProvider>
  );
}

export function AppProviders({ children }: PropsWithChildren) {
  return (
    <ThemeProvider>
      <ThemedProviders>{children}</ThemedProviders>
    </ThemeProvider>
  );
}
