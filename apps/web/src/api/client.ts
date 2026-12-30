import type { JobStatus } from './types/JobStatus';
import type { Me } from './types/Me';
import type { Upload } from './types/Upload';

export class Problem extends Error {
  constructor(
    public status: number,
    detail: string,
  ) {
    super(detail);
  }
}

let csrf = '';

async function fail(res: Response): Promise<never> {
  let detail = `The server answered ${res.status}.`;
  if (res.status === 429) detail = 'Too many requests. Wait a moment and try again.';
  try {
    detail = (await res.json()).detail ?? detail;
  } catch {
    /* not a problem document */
  }
  throw new Problem(res.status, detail);
}

async function request(method: string, path: string, body?: unknown, raw?: Blob): Promise<Response> {
  const headers: Record<string, string> = {};
  if (method !== 'GET') headers['X-CSRF-Token'] = csrf;
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  const res = await fetch(path, { method, headers, body: raw ?? (body === undefined ? undefined : JSON.stringify(body)) });
  if (res.status === 401) window.location.assign('/auth/login');
  if (!res.ok) await fail(res);
  return res;
}

async function json<T>(method: string, path: string, body?: unknown, raw?: Blob): Promise<T> {
  const res = await request(method, path, body, raw);
  const text = await res.text();
  return (text ? JSON.parse(text) : undefined) as T;
}

export const api = {
  get: <T>(path: string) => json<T>('GET', path),
  post: <T = void>(path: string, body?: unknown) => json<T>('POST', path, body),
  put: <T = void>(path: string, body: unknown) => json<T>('PUT', path, body),
  delete: <T = void>(path: string) => json<T>('DELETE', path),

  async me(): Promise<Me> {
    const res = await fetch('/api/me');
    if (res.status === 401) {
      window.location.assign('/auth/login');
      return new Promise(() => {});
    }
    if (!res.ok) await fail(res);
    const me = (await res.json()) as Me;
    csrf = me.csrf;
    return me;
  },

  /** Download the response of a POST as a file. */
  async postDownload(path: string, body: unknown) {
    const res = await request('POST', path, body);
    const name = /filename="([^"]+)"/.exec(res.headers.get('content-disposition') ?? '')?.[1] ?? 'download';
    const url = URL.createObjectURL(await res.blob());
    const a = document.createElement('a');
    a.href = url;
    a.download = name;
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 10_000);
  },

  /** Upload in chunks so large installers survive proxies and short outages. */
  async upload(file: File, progress?: (fraction: number) => void): Promise<string> {
    const CHUNK = 8 * 1024 * 1024;
    const { id } = await json<Upload>('POST', '/api/uploads', { name: file.name, size: file.size });
    let offset = 0;
    let failures = 0;
    while (offset < file.size) {
      try {
        const state = await json<Upload>('PATCH', `/api/uploads/${id}?offset=${offset}`, undefined, file.slice(offset, offset + CHUNK));
        offset = state.received;
        failures = 0;
      } catch (e) {
        const retryable = !(e instanceof Problem) || e.status >= 500 || e.status === 409 || e.status === 429;
        if (!retryable || ++failures > 4) throw e;
        await new Promise((r) => setTimeout(r, 1000 * failures));
        offset = (await json<Upload>('GET', `/api/uploads/${id}`)).received;
      }
      progress?.(offset / file.size);
    }
    return id;
  },

  /** Follow a job until it ends. */
  watch(job: JobStatus, update: (s: JobStatus) => void): Promise<JobStatus> {
    update(job);
    return new Promise((resolve, reject) => {
      const source = new EventSource(`/api/jobs/${job.id}/events`);
      source.onmessage = (e) => {
        const status = JSON.parse(e.data) as JobStatus;
        update(status);
        if (status.state !== 'running') {
          source.close();
          resolve(status);
        }
      };
      source.onerror = () => {
        if (source.readyState === EventSource.CLOSED) reject(new Problem(0, 'The connection to the job was lost.'));
      };
    });
  },
};

export function download(path: string) {
  const a = document.createElement('a');
  a.href = path;
  a.download = '';
  a.click();
}
