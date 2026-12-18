import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [react()],
  server: {
    host: '127.0.0.1',
    port: 5173,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:9090',
        changeOrigin: true,
      },
      '/auth': {
        target: 'http://127.0.0.1:9090',
        changeOrigin: true,
      },
      '/v1': {
        target: 'http://127.0.0.1:9090',
        changeOrigin: true,
      },
    },
  },
});
