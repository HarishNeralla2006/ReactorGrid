export type Language = 'CPP' | 'PYTHON' | 'RUST';
export type ExecutionMode = 'ONLINE_JUDGE' | 'RL_VERIFIER';
export type Verdict =
  | 'ACCEPTED'
  | 'WRONG_ANSWER'
  | 'TIME_LIMIT_EXCEEDED'
  | 'MEMORY_LIMIT_EXCEEDED'
  | 'RUNTIME_ERROR'
  | 'COMPILE_ERROR'
  | 'SECURITY_VIOLATION'
  | 'INTERNAL_ERROR';

export type WorkerState = 'IDLE' | 'COMPILING' | 'RUNNING' | 'TEARDOWN';

export interface ResourceLimits {
  time_limit_ms: number;
  memory_limit_mb: number;
  cpu_quota_pct: number;
  max_pids: number;
  max_output_bytes: number;
}

export interface TestCase {
  stdin: string;
  expected_stdout: string;
}

export interface IsolationAudit {
  namespaces_active: boolean;
  cgroup_v2_active: boolean;
  seccomp_active: boolean;
  ephemeral_fs_active: boolean;
  detail: string;
}

export interface TestCaseResult {
  index: number;
  verdict: Verdict;
  exec_time_ms: number;
  peak_memory_kb: number;
  stdout: string;
  stderr: string;
  exit_code: number;
  signal: number;
}

export interface ExecuteRequest {
  job_id?: string;
  language: Language;
  source_code: string;
  test_cases: TestCase[];
  limits: ResourceLimits;
  mode: ExecutionMode;
}

export interface ExecuteResponse {
  job_id: string;
  verdict: Verdict;
  reward_score: number;
  compile_time_ms: number;
  exec_time_ms: number;
  teardown_time_ms: number;
  peak_memory_kb: number;
  stdout: string;
  stderr: string;
  exit_code: number;
  signal: number;
  blocked_syscall: string;
  isolation_audit: IsolationAudit;
  case_results: TestCaseResult[];
}

export interface BatchVerifyResponse {
  batch_id: string;
  results: ExecuteResponse[];
  pass_rate: number;
  mean_reward: number;
  total_time_ms: number;
}

export interface WorkerSlot {
  slot_id: number;
  state: WorkerState;
  job_id: string;
  language: Language;
  elapsed_ms: number;
  last_verdict: Verdict;
  jobs_completed: number;
}

export interface RecentExecution {
  job_id: string;
  language: Language;
  mode: ExecutionMode;
  verdict: Verdict;
  reward_score: number;
  compile_time_ms: number;
  exec_time_ms: number;
  teardown_time_ms: number;
  peak_memory_kb: number;
  blocked_syscall: string;
  isolation_audit: IsolationAudit;
  timestamp_ms: number;
}

export interface PoolStatusResponse {
  worker_connected: boolean;
  error: string | null;
  total_workers: number;
  busy_workers: number;
  jobs_total: number;
  accepted_total: number;
  rejected_total: number;
  security_violations_total: number;
  mle_total: number;
  tle_total: number;
  throughput_eps: number;
  teardown_p50_ms: number;
  teardown_p95_ms: number;
  teardown_p99_ms: number;
  host_os: string;
  cgroup_v2_available: boolean;
  namespaces_available: boolean;
  seccomp_available: boolean;
  slots: WorkerSlot[];
  recent_executions: RecentExecution[];
}

export interface PresetSpec {
  id: string;
  label: string;
  shortLabel: string;
  category: 'SAFE' | 'RED_TEAM';
  expectedDefense?: string;
  language: Language;
  mode: ExecutionMode;
  code: string;
  stdin: string;
  expectedStdout: string;
  limits: ResourceLimits;
}

export function verdictBadgeClasses(verdict: Verdict): string {
  switch (verdict) {
    case 'ACCEPTED':
      return 'bg-emerald-500/15 text-emerald-300 border-emerald-500/40';
    case 'WRONG_ANSWER':
    case 'TIME_LIMIT_EXCEEDED':
    case 'COMPILE_ERROR':
      return 'bg-amber-500/15 text-amber-300 border-amber-500/40';
    case 'MEMORY_LIMIT_EXCEEDED':
    case 'SECURITY_VIOLATION':
      return 'bg-red-500/15 text-red-300 border-red-500/45';
    case 'RUNTIME_ERROR':
    case 'INTERNAL_ERROR':
    default:
      return 'bg-rose-500/15 text-rose-300 border-rose-500/40';
  }
}

export function formatVerdictShort(verdict: Verdict): string {
  switch (verdict) {
    case 'ACCEPTED':
      return 'AC';
    case 'WRONG_ANSWER':
      return 'WA';
    case 'TIME_LIMIT_EXCEEDED':
      return 'TLE';
    case 'MEMORY_LIMIT_EXCEEDED':
      return 'MLE';
    case 'RUNTIME_ERROR':
      return 'RE';
    case 'COMPILE_ERROR':
      return 'CE';
    case 'SECURITY_VIOLATION':
      return 'SEC';
    case 'INTERNAL_ERROR':
      return 'ERR';
  }
}
