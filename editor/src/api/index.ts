import { createClient } from './client';

export { createClient, createHttpClient, type ApiClient, type PageSummary } from './client';
export const api = createClient();
