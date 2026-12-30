import { defineConfig } from '@playwright/test';
export default defineConfig({
  workers: 1,
  timeout: 45000,
  use: {
    actionTimeout: 10000,
    baseURL: 'http://127.0.0.1:18769',
    launchOptions: { executablePath: process.env.CHROMIUM_PATH }
  },
  webServer: {
    command: 'cd .. && cargo test browser_server -- --ignored',
    url: 'http://127.0.0.1:18769/healthz',
    reuseExistingServer: false,
    timeout: 180000
  }
});
