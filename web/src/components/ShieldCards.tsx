import React from 'react';
import { Cpu, HardDrive, Lock, Network, ShieldAlert, ShieldCheck, ShieldOff } from 'lucide-react';
import type { ExecuteResponse, PoolStatusResponse } from '../types';

interface ShieldCardsProps {
  lastResult: ExecuteResponse | null;
  status: PoolStatusResponse | null;
  flashNonce: number;
}

interface ShieldState {
  key: 'namespaces' | 'cgroup' | 'seccomp' | 'rootfs';
  title: string;
  subtitle: string;
  icon: React.ReactNode;
  active: boolean;
  triggered: boolean;
  triggerLabel?: string;
  severity: 'ok' | 'amber' | 'crimson' | 'degraded';
}

export const ShieldCards: React.FC<ShieldCardsProps> = ({ lastResult, status, flashNonce }) => {
  const audit = lastResult?.isolation_audit;
  const verdict = lastResult?.verdict;
  const stderrLower = (lastResult?.stderr ?? '').toLowerCase();

  const forkContained =
    stderrLower.includes('pids.max') || stderrLower.includes('fork bomb');
  const oomTriggered = verdict === 'MEMORY_LIMIT_EXCEEDED';
  const tleTriggered = verdict === 'TIME_LIMIT_EXCEEDED';
  const secTriggered = verdict === 'SECURITY_VIOLATION';

  const shields: ShieldState[] = [
    {
      key: 'namespaces',
      title: 'Namespaces',
      subtitle: 'PID / NET / MNT / IPC / UTS',
      icon: <Network className="h-4 w-4" />,
      active: audit ? audit.namespaces_active : Boolean(status?.namespaces_available),
      triggered: secTriggered,
      triggerLabel: secTriggered ? 'NET ISOLATED (NO EGRESS)' : undefined,
      severity: secTriggered
        ? 'amber'
        : (audit ? audit.namespaces_active : status?.namespaces_available)
          ? 'ok'
          : 'degraded',
    },
    {
      key: 'cgroup',
      title: 'cgroups v2 Quotas',
      subtitle: 'memory.max / cpu.max / pids.max',
      icon: <Cpu className="h-4 w-4" />,
      active: audit ? audit.cgroup_v2_active : Boolean(status?.cgroup_v2_available),
      triggered: oomTriggered || forkContained || tleTriggered,
      triggerLabel: oomTriggered
        ? 'OOM KILL (memory.max)'
        : forkContained
          ? 'BLOCKED (pids.max)'
          : tleTriggered
            ? 'WATCHDOG cgroup.kill=1'
            : undefined,
      severity:
        oomTriggered || forkContained
          ? 'crimson'
          : tleTriggered
            ? 'amber'
            : (audit ? audit.cgroup_v2_active : status?.cgroup_v2_available)
              ? 'ok'
              : 'degraded',
    },
    {
      key: 'seccomp',
      title: 'seccomp-bpf Filter',
      subtitle: '24 Escape Syscalls -> SIGSYS',
      icon: <Lock className="h-4 w-4" />,
      active: audit ? audit.seccomp_active : Boolean(status?.seccomp_available),
      triggered: secTriggered,
      triggerLabel: secTriggered ? 'SIGSYS (31) KILLED' : undefined,
      severity: secTriggered
        ? 'crimson'
        : (audit ? audit.seccomp_active : status?.seccomp_available)
          ? 'ok'
          : 'degraded',
    },
    {
      key: 'rootfs',
      title: 'Ephemeral RootFS',
      subtitle: 'RO Bind + tmpfs /work + Wipe',
      icon: <HardDrive className="h-4 w-4" />,
      active: audit ? audit.ephemeral_fs_active : Boolean(status?.namespaces_available),
      triggered: false,
      severity: (audit ? audit.ephemeral_fs_active : status?.namespaces_available)
        ? 'ok'
        : 'degraded',
    },
  ];

  return (
    <section className="rounded-lg border border-hairline bg-slatepanel p-3.5">
      <div className="mb-2.5 flex items-center justify-between">
        <h2 className="text-[11px] font-semibold uppercase tracking-[0.14em] text-slate-300">
          Kernel Isolation Shields
        </h2>
        <span className="font-mono text-[10px] text-slate-500">
          {audit ? 'LIVE AUDIT' : 'HOST CAPABILITIES'}
        </span>
      </div>

      <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
        {shields.map((s) => {
          const animClass =
            s.triggered && s.severity === 'crimson'
              ? 'animate-shield-crimson border-breach bg-red-950/30'
              : s.triggered && s.severity === 'amber'
                ? 'animate-shield-amber border-hazard bg-amber-950/25'
                : s.active
                  ? 'border-emerald-500/35 bg-[#0C1419]'
                  : 'border-amber-500/30 bg-[#14130F]';

          return (
            <div
              key={`${s.key}-${flashNonce}`}
              className={`rounded-md border p-3 transition-colors ${animClass}`}
            >
              <div className="flex items-start justify-between gap-2">
                <div className="flex items-center gap-2 text-slate-200">
                  <span
                    className={
                      s.severity === 'crimson'
                        ? 'text-breach'
                        : s.severity === 'amber'
                          ? 'text-hazard'
                          : s.active
                            ? 'text-verified'
                            : 'text-amber-400/80'
                    }
                  >
                    {s.icon}
                  </span>
                  <div>
                    <div className="text-xs font-semibold tracking-tight">{s.title}</div>
                    <div className="font-mono text-[10px] text-slate-400">{s.subtitle}</div>
                  </div>
                </div>
                {s.triggered ? (
                  <ShieldAlert
                    className={`h-4 w-4 shrink-0 ${
                      s.severity === 'crimson' ? 'text-breach' : 'text-hazard'
                    }`}
                  />
                ) : s.active ? (
                  <ShieldCheck className="h-4 w-4 shrink-0 text-verified" />
                ) : (
                  <ShieldOff className="h-4 w-4 shrink-0 text-amber-400/80" />
                )}
              </div>

              <div className="mt-2.5 flex items-center justify-between gap-2">
                <span
                  className={`inline-flex items-center rounded border px-1.5 py-0.5 font-mono text-[10px] font-semibold uppercase tracking-wide ${
                    s.triggered && s.severity === 'crimson'
                      ? 'border-breach/60 bg-breach/20 text-red-200'
                      : s.triggered && s.severity === 'amber'
                        ? 'border-hazard/60 bg-hazard/20 text-amber-200'
                        : s.active
                          ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-300'
                          : 'border-amber-500/40 bg-amber-500/10 text-amber-300'
                  }`}
                >
                  {s.triggerLabel ? s.triggerLabel : s.active ? 'ACTIVE' : 'DEGRADED'}
                </span>
                {lastResult && s.key === 'rootfs' && (
                  <span className="font-mono text-[10px] text-slate-400">
                    wipe {lastResult.teardown_time_ms}ms
                  </span>
                )}
              </div>
            </div>
          );
        })}
      </div>

      {audit?.detail && (
        <div className="mt-2.5 rounded border border-hairline bg-[#080C12] px-2.5 py-1.5 font-mono text-[10.5px] text-slate-400">
          {audit.detail}
        </div>
      )}
    </section>
  );
};
