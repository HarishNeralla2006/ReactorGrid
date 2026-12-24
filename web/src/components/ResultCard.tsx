import React, { useState } from 'react';
import { Activity, Clock, MemoryStick, Terminal } from 'lucide-react';
import { verdictBadgeClasses, type ExecuteResponse } from '../types';

interface ResultCardProps {
  result: ExecuteResponse | null;
  memoryLimitMb: number;
  running: boolean;
}

type OutputTab = 'stdout' | 'stderr' | 'blocked' | 'audit';

export const ResultCard: React.FC<ResultCardProps> = ({ result, memoryLimitMb, running }) => {
  const [tab, setTab] = useState<OutputTab>('stdout');

  if (!result && !running) {
    return (
      <section className="rounded-lg border border-hairline bg-slatepanel p-4">
        <div className="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-[0.14em] text-slate-300">
          <Terminal className="h-3.5 w-3.5 text-reactor" />
          Execution Result
        </div>
        <div className="mt-4 rounded border border-dashed border-hairline bg-[#080C12] px-4 py-8 text-center font-mono text-xs text-slate-500">
          Awaiting sandbox submission. Select a preset or press EXECUTE IN SANDBOX.
        </div>
      </section>
    );
  }

  if (running && !result) {
    return (
      <section className="rounded-lg border border-reactor/40 bg-slatepanel p-4">
        <div className="flex items-center gap-2 font-mono text-xs text-reactor">
          <Activity className="h-4 w-4 animate-pulse" />
          Spawning isolated namespaces, cgroups v2 quotas, and seccomp-bpf filter...
        </div>
      </section>
    );
  }

  const r = result!;
  const totalTime = Math.max(1, r.compile_time_ms + r.exec_time_ms + r.teardown_time_ms);
  const compilePct = (r.compile_time_ms / totalTime) * 100;
  const execPct = (r.exec_time_ms / totalTime) * 100;
  const teardownPct = (r.teardown_time_ms / totalTime) * 100;

  const limitKb = Math.max(1024, memoryLimitMb * 1024);
  const ramPct = Math.min(100, (r.peak_memory_kb / limitKb) * 100);
  const rewardPct = Math.max(0, Math.min(100, r.reward_score * 100));

  const effectiveTab: OutputTab =
    tab === 'blocked' && !r.blocked_syscall && r.signal !== 31 ? 'stderr' : tab;

  return (
    <section className="rounded-lg border border-hairline bg-slatepanel p-3.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2.5">
          <span
            className={`inline-flex items-center rounded border px-2.5 py-1 font-mono text-xs font-bold tracking-wider ${verdictBadgeClasses(
              r.verdict,
            )}`}
          >
            {r.verdict}
          </span>
          <span className="font-mono text-[10.5px] text-slate-500">
            job {r.job_id.slice(0, 12)}
          </span>
        </div>

        {/* Reward Gauge */}
        <div className="flex items-center gap-2 rounded border border-hairline bg-[#080C12] px-2.5 py-1">
          <span className="text-[10px] font-semibold uppercase tracking-wider text-slate-400">
            Reward
          </span>
          <div className="h-2 w-20 overflow-hidden rounded-full bg-slate-800">
            <div
              className={`h-full transition-all duration-300 ${
                r.reward_score >= 0.99
                  ? 'bg-verified'
                  : r.reward_score > 0
                    ? 'bg-hazard'
                    : 'bg-breach'
              }`}
              style={{ width: `${rewardPct}%` }}
            />
          </div>
          <span className="font-mono text-xs font-bold text-slate-100">
            {r.reward_score.toFixed(2)}
          </span>
        </div>
      </div>

      {/* Stacked horizontal timing bar */}
      <div className="mt-3.5 space-y-1.5">
        <div className="flex items-center justify-between font-mono text-[10.5px]">
          <span className="flex items-center gap-1.5 text-slate-400">
            <Clock className="h-3 w-3 text-reactor" />
            Lifecycle Timing Breakdown
          </span>
          <span className="text-slate-300">
            {r.compile_time_ms + r.exec_time_ms + r.teardown_time_ms} ms total
          </span>
        </div>
        <div className="flex h-3 w-full overflow-hidden rounded bg-[#080C12] ring-1 ring-hairline">
          <div
            title={`Compile: ${r.compile_time_ms}ms`}
            className="bg-sky-500 transition-all duration-300"
            style={{ width: `${compilePct}%` }}
          />
          <div
            title={`Exec: ${r.exec_time_ms}ms`}
            className="bg-reactor transition-all duration-300"
            style={{ width: `${execPct}%` }}
          />
          <div
            title={`Teardown: ${r.teardown_time_ms}ms`}
            className="bg-verified transition-all duration-300"
            style={{ width: `${teardownPct}%` }}
          />
        </div>
        <div className="flex flex-wrap gap-x-4 gap-y-1 font-mono text-[10px] text-slate-400">
          <span className="flex items-center gap-1">
            <i className="inline-block h-2 w-2 rounded-sm bg-sky-500" />
            Compile {r.compile_time_ms}ms
          </span>
          <span className="flex items-center gap-1">
            <i className="inline-block h-2 w-2 rounded-sm bg-reactor" />
            Exec {r.exec_time_ms}ms
          </span>
          <span className="flex items-center gap-1">
            <i className="inline-block h-2 w-2 rounded-sm bg-verified" />
            Teardown {r.teardown_time_ms}ms
          </span>
          <span className="ml-auto text-slate-500">
            exit={r.exit_code} sig={r.signal}
          </span>
        </div>
      </div>

      {/* Peak RAM usage bar */}
      <div className="mt-3 space-y-1">
        <div className="flex items-center justify-between font-mono text-[10.5px]">
          <span className="flex items-center gap-1.5 text-slate-400">
            <MemoryStick className="h-3 w-3 text-hazard" />
            Peak Memory vs Limit
          </span>
          <span className="text-slate-200">
            {(r.peak_memory_kb / 1024).toFixed(2)} MB ({r.peak_memory_kb} KB) / {memoryLimitMb} MB
          </span>
        </div>
        <div className="h-2 w-full overflow-hidden rounded bg-[#080C12] ring-1 ring-hairline">
          <div
            className={`h-full transition-all duration-300 ${
              ramPct >= 90 ? 'bg-breach' : ramPct >= 70 ? 'bg-hazard' : 'bg-reactor'
            }`}
            style={{ width: `${ramPct}%` }}
          />
        </div>
      </div>

      {/* Tabbed Output */}
      <div className="mt-3.5">
        <div className="flex items-center gap-1 border-b border-hairline pb-1.5">
          {(
            [
              ['stdout', 'stdout'],
              ['stderr', 'stderr'],
              ['blocked', 'blocked_syscall'],
              ['audit', 'isolation_audit'],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              onClick={() => setTab(id)}
              className={`rounded px-2 py-1 font-mono text-[10.5px] transition-colors ${
                effectiveTab === id
                  ? 'bg-slateelevated text-reactor ring-1 ring-reactor/40'
                  : 'text-slate-400 hover:bg-[#0D131B] hover:text-slate-200'
              } ${id === 'blocked' && r.blocked_syscall ? 'text-breach' : ''}`}
            >
              {label}
              {id === 'blocked' && r.blocked_syscall ? ' !' : ''}
            </button>
          ))}
        </div>

        <pre className="mt-2 max-h-40 overflow-auto whitespace-pre-wrap break-words rounded border border-hairline bg-[#06090D] p-2.5 font-mono text-[11.5px] leading-relaxed text-slate-200">
          {effectiveTab === 'stdout' && (r.stdout || '(empty stdout)')}
          {effectiveTab === 'stderr' && (r.stderr || '(empty stderr)')}
          {effectiveTab === 'blocked' &&
            (r.blocked_syscall || 'No seccomp-bpf syscall violation recorded.')}
          {effectiveTab === 'audit' && JSON.stringify(r.isolation_audit, null, 2)}
        </pre>
      </div>
    </section>
  );
};
