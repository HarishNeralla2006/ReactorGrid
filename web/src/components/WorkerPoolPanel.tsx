import React from 'react';
import { Layers, Zap } from 'lucide-react';
import {
  formatVerdictShort,
  verdictBadgeClasses,
  type BatchVerifyResponse,
  type ExecuteResponse,
  type PoolStatusResponse,
  type WorkerSlot,
} from '../types';

interface WorkerPoolPanelProps {
  status: PoolStatusResponse | null;
  batchResult: BatchVerifyResponse | null;
  onInspectBatchJob: (job: ExecuteResponse) => void;
}

function slotAccent(slot: WorkerSlot): string {
  switch (slot.state) {
    case 'COMPILING':
      return 'border-sky-500/50 bg-sky-950/25 text-sky-300';
    case 'RUNNING':
      return 'border-reactor/60 bg-cyan-950/30 text-reactor';
    case 'TEARDOWN':
      return 'border-hazard/60 bg-amber-950/25 text-hazard';
    case 'IDLE':
    default:
      return 'border-hairline bg-[#0A0F16] text-slate-400';
  }
}

export const WorkerPoolPanel: React.FC<WorkerPoolPanelProps> = ({
  status,
  batchResult,
  onInspectBatchJob,
}) => {
  const slots = status?.slots ?? [];
  const recent = status?.recent_executions ?? [];

  return (
    <div className="space-y-3">
      {/* 16x RL Batch Stress Test Summary */}
      {batchResult && (
        <section className="rounded-lg border border-hazard/40 bg-slatepanel p-3.5">
          <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-[0.14em] text-hazard">
              <Zap className="h-3.5 w-3.5" />
              RL Batch Verify ({batchResult.results.length}x Concurrent)
            </div>
            <div className="flex items-center gap-3 font-mono text-[10.5px] text-slate-300">
              <span>
                pass{' '}
                <strong className="text-verified">
                  {(batchResult.pass_rate * 100).toFixed(1)}%
                </strong>
              </span>
              <span>
                mean reward{' '}
                <strong className="text-reactor">
                  {batchResult.mean_reward.toFixed(3)}
                </strong>
              </span>
              <span className="text-slate-400">{batchResult.total_time_ms}ms wall</span>
            </div>
          </div>
          <div className="grid grid-cols-4 gap-1.5 sm:grid-cols-8">
            {batchResult.results.map((item) => (
              <button
                key={item.job_id}
                type="button"
                onClick={() => onInspectBatchJob(item)}
                title={`${item.job_id} — ${item.verdict} (reward ${item.reward_score.toFixed(2)})`}
                className={`flex flex-col items-center rounded border px-1.5 py-1.5 font-mono text-[10px] transition hover:brightness-125 ${verdictBadgeClasses(
                  item.verdict,
                )}`}
              >
                <span className="font-bold">{formatVerdictShort(item.verdict)}</span>
                <span className="text-[9px] opacity-80">{item.reward_score.toFixed(2)}</span>
              </button>
            ))}
          </div>
        </section>
      )}

      {/* Live Tokio Worker Pool Grid */}
      <section className="rounded-lg border border-hairline bg-slatepanel p-3.5">
        <div className="mb-2.5 flex items-center justify-between">
          <h2 className="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-[0.14em] text-slate-300">
            <Layers className="h-3.5 w-3.5 text-reactor" />
            Tokio Worker Pool
          </h2>
          <span className="font-mono text-[10px] text-slate-400">
            {status?.worker_connected
              ? `p50 ${status.teardown_p50_ms.toFixed(1)}ms · p95 ${status.teardown_p95_ms.toFixed(1)}ms · p99 ${status.teardown_p99_ms.toFixed(1)}ms`
              : 'DISCONNECTED'}
          </span>
        </div>

        {slots.length === 0 ? (
          <div className="rounded border border-dashed border-hairline bg-[#080C12] px-3 py-5 text-center font-mono text-xs text-slate-500">
            Waiting for reactor-worker gRPC pool telemetry at ws://.../v1/telemetry
          </div>
        ) : (
          <div className="grid grid-cols-2 gap-2 sm:grid-cols-4">
            {slots.map((slot) => (
              <div
                key={slot.slot_id}
                className={`rounded-md border p-2 font-mono transition-colors ${slotAccent(slot)}`}
              >
                <div className="flex items-center justify-between text-[10px]">
                  <span className="text-slate-300">W-{slot.slot_id.toString().padStart(2, '0')}</span>
                  <span className="flex items-center gap-1 font-semibold">
                    {slot.state !== 'IDLE' && (
                      <span className="h-1.5 w-1.5 animate-ping rounded-full bg-current" />
                    )}
                    {slot.state}
                  </span>
                </div>
                <div className="mt-1.5 truncate text-[10px] text-slate-400">
                  {slot.state === 'IDLE' ? `done: ${slot.jobs_completed}` : slot.job_id}
                </div>
                <div className="mt-0.5 flex items-center justify-between text-[9.5px] text-slate-500">
                  <span>{slot.language}</span>
                  <span>
                    {slot.state === 'IDLE'
                      ? formatVerdictShort(slot.last_verdict)
                      : `${slot.elapsed_ms}ms`}
                  </span>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* Recent Executions Feed */}
      <section className="rounded-lg border border-hairline bg-slatepanel p-3.5">
        <div className="mb-2 flex items-center justify-between">
          <h2 className="text-[11px] font-semibold uppercase tracking-[0.14em] text-slate-300">
            Recent Executions Feed
          </h2>
          <span className="font-mono text-[10px] text-slate-500">
            total {status?.jobs_total ?? 0} · ac {status?.accepted_total ?? 0} · sec{' '}
            {status?.security_violations_total ?? 0} · mle {status?.mle_total ?? 0} · tle{' '}
            {status?.tle_total ?? 0}
          </span>
        </div>

        <div className="max-h-44 overflow-auto rounded border border-hairline bg-[#06090D]">
          {recent.length === 0 ? (
            <div className="p-4 text-center font-mono text-[11px] text-slate-500">
              No executions recorded yet.
            </div>
          ) : (
            <table className="w-full text-left font-mono text-[10.5px]">
              <thead className="sticky top-0 bg-[#0A0F16] text-slate-500">
                <tr>
                  <th className="px-2.5 py-1.5 font-medium">Job</th>
                  <th className="px-2 py-1.5 font-medium">Lang</th>
                  <th className="px-2 py-1.5 font-medium">Verdict</th>
                  <th className="px-2 py-1.5 font-medium">Reward</th>
                  <th className="px-2 py-1.5 font-medium text-right">Exec/Wipe</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-hairline/60">
                {recent.slice(0, 14).map((e) => (
                  <tr key={`${e.job_id}-${e.timestamp_ms}`} className="hover:bg-slateelevated/40">
                    <td className="px-2.5 py-1.5 text-slate-300">{e.job_id.slice(0, 10)}</td>
                    <td className="px-2 py-1.5 text-slate-400">{e.language}</td>
                    <td className="px-2 py-1.5">
                      <span
                        className={`rounded border px-1.5 py-0.5 text-[9.5px] font-semibold ${verdictBadgeClasses(
                          e.verdict,
                        )}`}
                      >
                        {formatVerdictShort(e.verdict)}
                      </span>
                    </td>
                    <td className="px-2 py-1.5 text-slate-300">{e.reward_score.toFixed(2)}</td>
                    <td className="px-2 py-1.5 text-right text-slate-400">
                      {e.exec_time_ms}ms / {e.teardown_time_ms}ms
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </section>
    </div>
  );
};
