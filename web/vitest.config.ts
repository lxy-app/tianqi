import { defineConfig } from 'vitest/config';

export default defineConfig({
  test: {
    environment: 'jsdom',
    setupFiles: ['./src/test/setup.ts'],
    include: ['src/**/*.{test,spec}.{ts,tsx}'],
    css: false,
    clearMocks: true,
    restoreMocks: true,
    // Ant Design multi-step jsdom interactions are CPU-intensive in CI.
    testTimeout: 30_000,
    maxWorkers: 2,
  },
});
