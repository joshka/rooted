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
  /** The folder read, when this is a rescan of part of the root. */
  partial_path: string | null;
}

/** One item in the tree. Only the folder asked for and its direct children list their contents. */
export interface TreeNode {
  path: string;
  name: string;
  entry_type: EntryType;
  size_bytes: number;
  file_count: number;
  child_count: number;
  /** How many files and folders inside could not be read, so that the size is too low. */
  unreadable_count: number;
  modified_at: string | null;
  freshness: Freshness;
  /** Null unless comparing with another scan. */
  previous_size_bytes: number | null;
  /** Largest first, and limited to the largest few. */
  children: TreeNode[];
  /** Everything in this folder that is not in `children`. */
  other: {
    count: number;
    size_bytes: number;
    unreadable_count: number;
    previous_size_bytes: number | null;
  } | null;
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
  /** Folders that are newer than `scan`, when this shows the present. */
  rescans: Array<{ path: string; completed_at: string }>;
}

export interface ScanProgress {
  scan_id: number;
  /** A folder being read at the moment. */
  current_path: string | null;
  files_processed: number;
  dirs_processed: number;
  bytes_observed: number;
  updated_at: string;
}

/** What is happening to a root right now. */
export interface Status {
  root_path: string;
  running_scan: Scan | null;
  progress: ScanProgress | null;
  /** From 0 to 99, or null on a first scan. */
  estimated_percent: number | null;
  /** Waiting for another root's scan to finish. */
  queued: boolean;
  completed_scan: Scan | null;
  /** The newest scan that ended, if it failed or was interrupted. */
  failed_scan: Scan | null;
  /** The newest rescan of one folder that ended. */
  last_rescan: Scan | null;
}

export interface RootStatus {
  id: string;
  name: string;
  path: string;
  /** The last completed full scan. */
  last_scan: Scan | null;
  next_scan_at: string | null;
  queued: boolean;
}

export interface ScanListResponse {
  configured_roots: string[];
  roots: RootStatus[];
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

export async function runScan(rootPath?: string, path?: string): Promise<RunScanResponse> {
  const response = await fetchSignedIn('/api/scans/run', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ root_path: rootPath, path }),
  });
  return readJson<RunScanResponse>(response);
}

/** Ask a scan to stop. It may take a moment, and may turn out to have finished already. */
export async function cancelScan(scanId: number): Promise<void> {
  const response = await fetchSignedIn(`/api/scans/${scanId}/cancel`, { method: 'POST' });
  if (!response.ok && response.status !== 409) await readJson(response);
}

export function getStatus(rootPath: string): Promise<Status> {
  return apiFetch<Status>(`/api/status?${new URLSearchParams({ root_path: rootPath })}`);
}

export interface TreeQuery {
  rootPath?: string;
  path?: string;
  scanId?: string;
  compareScanId?: string;
  /** Leave out this many of the folder's largest items, to list the ones after them. */
  from?: number;
}

/** The most items the server lists directly inside a folder at once. */
export const LISTED_AT_ONCE = 40;

export function getTree(query: TreeQuery): Promise<TreeResponse> {
  return apiFetch<TreeResponse>(`/api/tree?${treeParams(query)}`);
}

/** The biggest changes, naming the folders responsible rather than everything above them. */
export interface ChangesResponse {
  scan: Scan;
  compare_scan: Scan;
  size_bytes: number;
  previous_size_bytes: number;
  unreadable_count: number;
  changes: Array<{
    path: string;
    name: string;
    entry_type: EntryType;
    size_bytes: number;
    previous_size_bytes: number;
    unreadable_count: number;
  }>;
}

export function getChanges(query: TreeQuery): Promise<ChangesResponse> {
  return apiFetch<ChangesResponse>(`/api/changes?${treeParams(query)}`);
}

export const HISTORY_RANGES = ['30d', '90d', '1y'] as const;
export type HistoryRange = (typeof HISTORY_RANGES)[number];

export interface HistoryPoint {
  scan_id: number;
  completed_at: string;
  /** Null if the path did not exist then. */
  size_bytes: number | null;
  /** How many files and folders the size leaves out because they could not be read. */
  unreadable_count: number;
}

export function getHistory(
  rootPath: string,
  path: string,
  range: HistoryRange,
): Promise<{ points: HistoryPoint[] }> {
  return apiFetch(`/api/history?${new URLSearchParams({ root_path: rootPath, path, range })}`);
}

/** Things that disappeared are normal during a scan, and nothing is missing because of them. */
export type IssueCause = 'permission_denied' | 'read_error' | 'other' | 'disappeared';

export interface IssuesQuery {
  rootPath?: string;
  path?: string;
  scanId?: string;
  cause?: IssueCause;
  from?: number;
}

export interface IssuesResponse {
  unreadable_count: number;
  causes: Array<{ cause: IssueCause; count: number }>;
  /** How many the server can list, which is limited for each scan. */
  listed_count: number;
  issues: Array<{ id: number; path: string; message: string; cause: IssueCause }>;
}

export function getIssues({ cause, ...query }: IssuesQuery): Promise<IssuesResponse> {
  const params = treeParams(query);
  if (cause) params.set('cause', cause);
  return apiFetch<IssuesResponse>(`/api/issues?${params}`);
}

function treeParams({ rootPath, path, scanId, compareScanId, from }: TreeQuery): URLSearchParams {
  const params = new URLSearchParams();
  if (rootPath) params.set('root_path', rootPath);
  if (path) params.set('path', path);
  if (scanId) params.set('scan_id', scanId);
  if (from) params.set('from', String(from));
  if (compareScanId) params.set('compare_scan_id', compareScanId);
  return params;
}

/** A filesystem and the roots on it. */
export interface Disk {
  roots: string[];
  total_bytes: number;
  used_bytes: number;
  available_bytes: number;
  sampled_at: string;
  /** Null when usage is not growing, or there is not enough history. */
  estimate: { kind: 'days'; days: number } | { kind: 'over_a_year' } | null;
}

export function getDisks(): Promise<{ disks: Disk[] }> {
  return apiFetch<{ disks: Disk[] }>('/api/disks');
}

export interface SearchHit {
  path: string;
  name: string;
  entry_type: EntryType;
  size_bytes: number;
  modified_at: string | null;
}

export interface SearchResponse {
  /** Null before the first scan finishes. */
  scan: Scan | null;
  path: string;
  results: SearchHit[];
  total: number;
  /** Smaller files are not stored by name. */
  small_file_bytes: number;
}

export function search(query: TreeQuery & { text: string; extension: string; minSize: number }) {
  const params = new URLSearchParams();
  if (query.rootPath) params.set('root_path', query.rootPath);
  if (query.path) params.set('path', query.path);
  if (query.scanId) params.set('scan_id', query.scanId);
  if (query.text) params.set('q', query.text);
  if (query.extension) params.set('extension', query.extension);
  if (query.minSize) params.set('min_size', String(query.minSize));
  return apiFetch<SearchResponse>(`/api/search?${params.toString()}`);
}

export interface Suggestion {
  path: string;
  size_bytes: number;
  level: 'usually_safe' | 'check_first';
  reason: string;
  command: string | null;
  command_note: string | null;
}

export interface SuggestionResponse {
  /** Null before the first scan finishes. */
  scan: Scan | null;
  suggestions: Suggestion[];
  usually_safe_bytes: number;
  check_first_bytes: number;
}

export function getSuggestions(rootPath: string): Promise<SuggestionResponse> {
  return apiFetch<SuggestionResponse>(`/api/suggestions?${new URLSearchParams({ root_path: rootPath })}`);
}
