import { defineConfig } from '@playwright/test';

// Needs a running server with DEV_AUTH=1 (see README).
export default defineConfig({
  testDir: 'e2e',
  use: {
    baseURL: process.env.E2E_BASE_URL ?? 'http://localhost:8099',
    launchOptions: { executablePath: process.env.CHROMIUM_PATH },
  },
  reporter: 'list',
  workers: 1,
});
