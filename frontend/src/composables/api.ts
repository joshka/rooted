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

export interface ScanProgress {
  scan_id: number;
  current_path: string | null;
  files_processed: number;
  dirs_processed: number;
  bytes_observed: number;
  updated_at: string;
}

export interface ScanIssue {
  id: number;
  scan_id: number;
  path: string;
  message: string;
  created_at: string;
}

export interface PathNode {
  path: string;
  name: string;
  entry_type: EntryType;
  size_bytes: number;
  apparent_size_bytes: number;
  file_count: number;
  child_count: number;
  modified_at: string | null;
  freshness: Freshness;
  source_scan_id: number | null;
}

export interface EffectiveScan {
  requested_scan_id: number | null;
  current_scan: Scan | null;
  previous_scan: Scan | null;
  progress: ScanProgress | null;
}

export interface DiffSummary {
  path: string;
  from_scan_id: number;
  to_scan_id: number;
  previous_size_bytes: number;
  current_size_bytes: number;
  size_delta_bytes: number;
  previous_file_count: number;
  current_file_count: number;
  file_count_delta: number;
}

export interface OverviewResponse {
  effective_scan: EffectiveScan;
  root_path: string;
  summary: PathNode;
  children: PathNode[];
  comparison: DiffSummary | null;
  issues: ScanIssue[];
}

export interface PathResponse {
  effective_scan: EffectiveScan;
  path: string;
  breadcrumbs: Array<{ path: string; name: string }>;
  summary: PathNode;
  children: PathNode[];
  issues: ScanIssue[];
}

export interface TreemapResponse {
  effective_scan: EffectiveScan;
  path: string;
  summary: PathNode;
  children: PathNode[];
}

export interface ProgressResponse {
  effective_scan: EffectiveScan;
  issues: ScanIssue[];
}

export interface DiffResponse {
  path: string;
  summary: DiffSummary;
  children: Array<{
    path: string;
    name: string;
    entry_type: EntryType;
    previous_size_bytes: number;
    current_size_bytes: number;
    size_delta_bytes: number;
    previous_file_count: number;
    current_file_count: number;
    file_count_delta: number;
  }>;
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

async function apiFetch<T>(path: string): Promise<T> {
  const response = await fetchSignedIn(path);
  if (!response.ok) {
    const body = await response.text();
    throw new Error(body || `${response.status} ${response.statusText}`);
  }
  return (await response.json()) as T;
}

export function listScans(rootPath?: string): Promise<ScanListResponse> {
  const params = new URLSearchParams();
  if (rootPath) params.set('root_path', rootPath);
  return apiFetch<ScanListResponse>(`/api/scans?${params.toString()}`);
}

export function runScan(rootPath?: string): Promise<RunScanResponse> {
  return fetchSignedIn('/api/scans/run', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ root_path: rootPath }),
  }).then(async (response) => {
    if (!response.ok) {
      throw new Error(await response.text());
    }
    return (await response.json()) as RunScanResponse;
  });
}

export function getOverview(rootPath?: string, scanId?: number): Promise<OverviewResponse> {
  const params = new URLSearchParams();
  if (rootPath) params.set('root_path', rootPath);
  if (scanId) params.set('scan_id', String(scanId));
  return apiFetch<OverviewResponse>(`/api/overview?${params.toString()}`);
}

export function getPath(rootPath: string | undefined, path: string, scanId?: number): Promise<PathResponse> {
  const params = new URLSearchParams();
  params.set('path', path);
  if (rootPath) params.set('root_path', rootPath);
  if (scanId) params.set('scan_id', String(scanId));
  return apiFetch<PathResponse>(`/api/path?${params.toString()}`);
}

export function getTreemap(rootPath: string | undefined, path: string, scanId?: number): Promise<TreemapResponse> {
  const params = new URLSearchParams();
  params.set('path', path);
  if (rootPath) params.set('root_path', rootPath);
  if (scanId) params.set('scan_id', String(scanId));
  return apiFetch<TreemapResponse>(`/api/treemap?${params.toString()}`);
}

export function getProgress(scanId: number): Promise<ProgressResponse> {
  return apiFetch<ProgressResponse>(`/api/scans/${scanId}/progress`);
}

export function getDiff(fromScan: number, toScan: number, path: string): Promise<DiffResponse> {
  const params = new URLSearchParams({
    from_scan: String(fromScan),
    to_scan: String(toScan),
    path,
  });
  return apiFetch<DiffResponse>(`/api/diff?${params.toString()}`);
}

