import { fetchSignedIn } from './session';

export type ScanStatus = 'running' | 'completed' | 'failed' | 'abandoned' | 'cancelled';
export type Freshness = 'fresh' | 'stale' | 'scanning' | 'unknown';
export type EntryType = 'root' | 'directory' | 'file' | 'symlink' | 'other';

export interface Scan {
  id: number;
  root_path: string;
  started_at: string;
  completed_at: string | null;
  status: ScanStatus;
  label: string | null;
  previous_scan_id: number | null;
  error_message: string | null;
}

/** One item in the tree. Only the folder asked for and its direct children list their contents. */
export interface TreeNode {
  path: string;
  name: string;
  entry_type: EntryType;
  size_bytes: number;
  file_count: number;
  child_count: number;
  modified_at: string | null;
  freshness: Freshness;
  /** Null unless comparing with another scan. */
  previous_size_bytes: number | null;
  /** Largest first, and limited to the largest few. */
  children: TreeNode[];
  /** Everything in this folder that is not in `children`. */
  other: { count: number; size_bytes: number; previous_size_bytes: number | null } | null;
}

export interface TreeResponse {
  root_path: string;
  path: string;
  /** The completed scan shown, or null before the first one finishes. */
  scan: Scan | null;
  running_scan: Scan | null;
  compare_scan: Scan | null;
  breadcrumbs: Array<{ path: string; name: string }>;
  node: TreeNode;
}

export interface ScanListResponse {
  configured_roots: string[];
  scans: Scan[];
}

export interface RunScanResponse {
  /** Null when the scan has to wait for another one to finish. */
  scan: Scan | null;
  queued: boolean;
}

/** Reads the response, or throws an error with the server's own explanation. */
async function readJson<T>(response: Response): Promise<T> {
  if (response.ok) return (await response.json()) as T;
  const body = await response.text();
  let message = body;
  try {
    message = JSON.parse(body).error ?? body;
  } catch {
    // Not from the API, so show it as it is.
  }
  throw new Error(message || `${response.status} ${response.statusText}`);
}

async function apiFetch<T>(path: string): Promise<T> {
  return readJson<T>(await fetchSignedIn(path));
}

export function listScans(rootPath?: string): Promise<ScanListResponse> {
  const params = new URLSearchParams();
  if (rootPath) params.set('root_path', rootPath);
  return apiFetch<ScanListResponse>(`/api/scans?${params.toString()}`);
}

export async function runScan(rootPath?: string): Promise<RunScanResponse> {
  const response = await fetchSignedIn('/api/scans/run', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ root_path: rootPath }),
  });
  return readJson<RunScanResponse>(response);
}

export interface TreeQuery {
  rootPath?: string;
  path?: string;
  scanId?: string;
}

export function getTree({ rootPath, path, scanId }: TreeQuery): Promise<TreeResponse> {
  const params = new URLSearchParams();
  if (rootPath) params.set('root_path', rootPath);
  if (path) params.set('path', path);
  if (scanId) params.set('scan_id', scanId);
  return apiFetch<TreeResponse>(`/api/tree?${params.toString()}`);
}
