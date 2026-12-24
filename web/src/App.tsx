import React, { useEffect, useState } from 'react';
import {
  AlertTriangle,
  Flame,
  Loader2,
  Play,
  Shield,
  Zap,
} from 'lucide-react';
import { CodeEditor } from './components/CodeEditor';
import { ResultCard } from './components/ResultCard';
import { ShieldCards } from './components/ShieldCards';
import { WorkerPoolPanel } from './components/WorkerPoolPanel';
import { build16xRlBatch, PRESETS } from './presets';
import type {
  BatchVerifyResponse,
  ExecuteResponse,
  ExecutionMode,
  Language,
  PoolStatusResponse,
  PresetSpec,
} from './types';

function wsUrlForTelemetry(): string {
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  return `${proto}//${window.location.host}/v1/telemetry`;
}

function filenameForLang(lang: Language): string {
  if (lang === 'CPP') return 'main.cpp';
  if (lang === 'RUST') return 'main.rs';
  return 'main.py';
}

export const App: React.FC = () => {
  const initialPreset = PRESETS[0];
  const [activePresetId, setActivePresetId] = useState(initialPreset.id);
  const [language, setLanguage] = useState<Language>(initialPreset.language);
  const [mode, setMode] = useState<ExecutionMode>(initialPreset.mode);
  const [code, setCode] = useState(initialPreset.code);
  const [stdin, setStdin] = useState(initialPreset.stdin);
  const [expectedStdout, setExpectedStdout] = useState(initialPreset.expectedStdout);
  const [timeLimitMs, setTimeLimitMs] = useState(initialPreset.limits.time_limit_ms);
  const [memoryLimitMb, setMemoryLimitMb] = useState(initialPreset.limits.memory_limit_mb);
  const [maxPids, setMaxPids] = useState(initialPreset.limits.max_pids);

  const [wsOnline, setWsOnline] = useState(false);
  const [status, setStatus] = useState<PoolStatusResponse | null>(null);
  const [result, setResult] = useState<ExecuteResponse | null>(null);
  const [batchResult, setBatchResult] = useState<BatchVerifyResponse | null>(null);
  const [executing, setExecuting] = useState(false);
  const [batchRunning, setBatchRunning] = useState(false);
  const [apiError, setApiError] = useState<string | null>(null);
  const [flashNonce, setFlashNonce] = useState(0);

  useEffect(() => {
    let socket: WebSocket | null = null;
    let reconnectTimer: number | undefined;
    let closedByUnmount = false;

    const connect = () => {
      try {
        socket = new WebSocket(wsUrlForTelemetry());
        socket.onopen = () => setWsOnline(true);
        socket.onmessage = (evt) => {
          try {
            const payload = JSON.parse(evt.data) as PoolStatusResponse;
            setStatus(payload);
            setWsOnline(payload.worker_connected);
          } catch {
            // ignore malformed frame
          }
        };
        socket.onclose = () => {
          setWsOnline(false);
          if (!closedByUnmount) {
            reconnectTimer = window.setTimeout(connect, 1500);
          }
        };
        socket.onerror = () => {
          socket?.close();
        };
      } catch {
        setWsOnline(false);
        if (!closedByUnmount) {
          reconnectTimer = window.setTimeout(connect, 1500);
        }
      }
    };

    connect();
    return () => {
      closedByUnmount = true;
      if (reconnectTimer) window.clearTimeout(reconnectTimer);
      socket?.close();
    };
  }, []);

  const applyPreset = (preset: PresetSpec) => {
    setActivePresetId(preset.id);
    setLanguage(preset.language);
    setMode(preset.mode);
    setCode(preset.code);
    setStdin(preset.stdin);
    setExpectedStdout(preset.expectedStdout);
    setTimeLimitMs(preset.limits.time_limit_ms);
    setMemoryLimitMb(preset.limits.memory_limit_mb);
    setMaxPids(preset.limits.max_pids);
    setApiError(null);
  };

  const handleExecute = async () => {
    setExecuting(true);
    setApiError(null);
    try {
      const resp = await fetch('/v1/execute', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          language,
          source_code: code,
          mode,
          test_cases: [{ stdin, expected_stdout: expectedStdout }],
          limits: {
            time_limit_ms: Math.max(50, Number(timeLimitMs) || 2000),
            memory_limit_mb: Math.max(8, Number(memoryLimitMb) || 128),
            cpu_quota_pct: 100,
            max_pids: Math.max(4, Number(maxPids) || 32),
            max_output_bytes: 65536,
          },
        }),
      });
      const data = await resp.json();
      if (!resp.ok) {
        setApiError(data.error ?? `HTTP ${resp.status}`);
        return;
      }
      setResult(data as ExecuteResponse);
      setFlashNonce((n) => n + 1);
    } catch (err) {
      setApiError(
        `Gateway unreachable: ${err instanceof Error ? err.message : String(err)}`,
      );
    } finally {
      setExecuting(false);
    }
  };

  const handleBatchStressTest = async () => {
    setBatchRunning(true);
    setApiError(null);
    try {
      const resp = await fetch('/v1/batch-verify', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          batch_id: `stress-${Date.now()}`,
          jobs: build16xRlBatch(),
        }),
      });
      const data = await resp.json();
      if (!resp.ok) {
        setApiError(data.error ?? `HTTP ${resp.status}`);
        return;
      }
      const batch = data as BatchVerifyResponse;
      setBatchResult(batch);
      if (batch.results.length > 0) {
        const highlight =
          batch.results.find((r) => r.verdict === 'SECURITY_VIOLATION') ?? batch.results[0];
        setResult(highlight);
        setFlashNonce((n) => n + 1);
      }
    } catch (err) {
      setApiError(
        `Batch request failed: ${err instanceof Error ? err.message : String(err)}`,
      );
    } finally {
      setBatchRunning(false);
    }
  };

  const safePresets = PRESETS.filter((p) => p.category === 'SAFE');
  const redPresets = PRESETS.filter((p) => p.category === 'RED_TEAM');
  const busyPct =
    status && status.total_workers > 0
      ? Math.round((status.busy_workers / status.total_workers) * 100)
      : 0;
  const degradedHost =
    status &&
    status.worker_connected &&
    (!status.cgroup_v2_available ||
      !status.namespaces_available ||
      !status.seccomp_available);

  return (
    <div className="reactor-grid-bg min-h-screen bg-obsidian text-slate-100">
      {/* Top Telemetry Bar */}
      <header className="sticky top-0 z-20 border-b border-hairline bg-[#080B0F]/95 backdrop-blur">
        <div className="mx-auto flex max-w-[1600px] flex-wrap items-center justify-between gap-4 px-4 py-2.5">
          <div className="flex items-center gap-3">
            <div className="flex h-8 w-8 items-center justify-center rounded-md border border-reactor/50 bg-reactor/10 shadow-[0_0_16px_rgba(6,182,212,0.2)]">
              <Shield className="h-4 w-4 text-reactor" />
            </div>
            <div>
              <h1 className="font-mono text-sm font-bold tracking-[0.14em] text-slate-100">
                REACTORGRID <span className="text-reactor">//</span> KERNEL SANDBOX
              </h1>
              <p className="font-mono text-[10px] text-slate-500">
                {status?.host_os
                  ? `host ${status.host_os} · gRPC Worker Pool · Deterministic Teardown`
                  : 'Rust · Tonic gRPC · Linux Namespaces · cgroups v2 · seccomp-bpf'}
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-3 font-mono text-[11px]">
            {/* WebSocket Status Pill */}
            <div
              className={`flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-[10.5px] font-semibold tracking-wider ${
                wsOnline
                  ? 'border-emerald-500/40 bg-emerald-500/10 text-emerald-300'
                  : 'border-red-500/40 bg-red-500/10 text-red-300'
              }`}
            >
              <span
                className={`h-2 w-2 rounded-full ${
                  wsOnline ? 'animate-pulse bg-verified' : 'bg-breach'
                }`}
              />
              {wsOnline ? 'ONLINE' : 'OFFLINE'}
            </div>

            {/* Active Workers Gauge */}
            <div className="flex items-center gap-2 rounded border border-hairline bg-slatepanel px-2.5 py-1">
              <span className="text-[10px] text-slate-400">WORKERS</span>
              <div className="h-1.5 w-16 overflow-hidden rounded-full bg-slate-800">
                <div
                  className="h-full bg-reactor transition-all duration-200"
                  style={{ width: `${busyPct}%` }}
                />
              </div>
              <span className="font-semibold text-slate-100">
                {status?.busy_workers ?? 0} / {status?.total_workers ?? 0} BUSY
              </span>
            </div>

            {/* Throughput */}
            <div className="rounded border border-hairline bg-slatepanel px-2.5 py-1">
              <span className="text-[10px] text-slate-400">RATE </span>
              <span className="font-semibold text-reactor">
                {(status?.throughput_eps ?? 0).toFixed(1)} exec/s
              </span>
            </div>

            {/* Median Teardown */}
            <div className="rounded border border-hairline bg-slatepanel px-2.5 py-1">
              <span className="text-[10px] text-slate-400">TEARDOWN p50 </span>
              <span className="font-semibold text-verified">
                {(status?.teardown_p50_ms ?? 0).toFixed(1)} ms
              </span>
            </div>
          </div>
        </div>

        {/* Honest Host Isolation Telemetry Banner */}
        {degradedHost && (
          <div className="border-t border-amber-500/30 bg-amber-950/35 px-4 py-1.5">
            <div className="mx-auto flex max-w-[1600px] items-center gap-2 font-mono text-[11px] text-amber-200">
              <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-hazard" />
              <span>
                Honest Telemetry: Kernel isolation is degraded on{' '}
                <strong>{status.host_os}</strong> (ns={String(status.namespaces_available)},
                cg2={String(status.cgroup_v2_available)}, seccomp=
                {String(status.seccomp_available)}). Use WSL2 Ubuntu (
                <code>scripts/setup_wsl2.ps1</code>) or{' '}
                <code>docker compose up --build</code> for full enforcement.
              </span>
            </div>
          </div>
        )}
      </header>

      {/* Main Split Console */}
      <main className="mx-auto grid max-w-[1600px] grid-cols-1 gap-4 p-4 lg:grid-cols-12">
        {/* Left Pane — IDE & Red-Team Attack Presets */}
        <section className="space-y-3 lg:col-span-6">
          <div className="rounded-lg border border-hairline bg-slatepanel p-3.5">
            {/* Presets */}
            <div className="space-y-2">
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="mr-1 text-[10px] font-semibold uppercase tracking-[0.12em] text-slate-500">
                  Verified
                </span>
                {safePresets.map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    onClick={() => applyPreset(p)}
                    className={`rounded border px-2 py-1 font-mono text-[10.5px] transition ${
                      activePresetId === p.id
                        ? 'border-reactor bg-reactor/15 text-cyan-200'
                        : 'border-hairline bg-[#0B1017] text-slate-300 hover:border-slate-600'
                    }`}
                  >
                    {p.shortLabel}
                  </button>
                ))}
              </div>
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="mr-1 flex items-center gap-1 text-[10px] font-semibold uppercase tracking-[0.12em] text-breach">
                  <Flame className="h-3 w-3" />
                  Red Team
                </span>
                {redPresets.map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    onClick={() => applyPreset(p)}
                    title={p.expectedDefense}
                    className={`rounded border px-2 py-1 font-mono text-[10.5px] transition ${
                      activePresetId === p.id
                        ? 'border-breach bg-breach/20 text-red-200 shadow-[0_0_12px_rgba(239,68,68,0.2)]'
                        : 'border-red-900/60 bg-red-950/20 text-red-300 hover:border-breach/70'
                    }`}
                  >
                    {p.shortLabel}
                  </button>
                ))}
              </div>
            </div>

            {/* Editor Toolbar */}
            <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-y border-hairline py-2">
              <div className="flex items-center gap-1.5">
                {(['CPP', 'PYTHON', 'RUST'] as Language[]).map((l) => (
                  <button
                    key={l}
                    type="button"
                    onClick={() => setLanguage(l)}
                    className={`rounded px-2.5 py-1 font-mono text-[11px] font-semibold transition ${
                      language === l
                        ? 'bg-reactor/20 text-reactor ring-1 ring-reactor/50'
                        : 'bg-[#0A0F16] text-slate-400 hover:text-slate-200'
                    }`}
                  >
                    {l === 'CPP' ? 'C++' : l === 'PYTHON' ? 'Python' : 'Rust'}
                  </button>
                ))}
                <span className="ml-2 font-mono text-[10.5px] text-slate-500">
                  /work/{filenameForLang(language)}
                </span>
              </div>

              <div className="flex items-center rounded border border-hairline bg-[#080C12] p-0.5 font-mono text-[10.5px]">
                <button
                  type="button"
                  onClick={() => setMode('ONLINE_JUDGE')}
                  className={`rounded px-2 py-1 transition ${
                    mode === 'ONLINE_JUDGE'
                      ? 'bg-slateelevated text-emerald-300'
                      : 'text-slate-400 hover:text-slate-200'
                  }`}
                >
                  Online Judge
                </button>
                <button
                  type="button"
                  onClick={() => setMode('RL_VERIFIER')}
                  className={`rounded px-2 py-1 transition ${
                    mode === 'RL_VERIFIER'
                      ? 'bg-slateelevated text-reactor'
                      : 'text-slate-400 hover:text-slate-200'
                  }`}
                >
                  RL Verifier
                </button>
              </div>
            </div>

            {/* Monospace Code Editor */}
            <div className="mt-3">
              <CodeEditor value={code} onChange={setCode} language={language} />
            </div>

            {/* stdin / expected_stdout */}
            <div className="mt-3 grid grid-cols-1 gap-2.5 sm:grid-cols-2">
              <label className="block">
                <span className="mb-1 block font-mono text-[10px] uppercase tracking-wider text-slate-400">
                  stdin
                </span>
                <textarea
                  value={stdin}
                  onChange={(e) => setStdin(e.target.value)}
                  rows={3}
                  spellCheck={false}
                  className="w-full rounded border border-hairline bg-[#06090D] p-2 font-mono text-[11.5px] text-slate-200 outline-none focus:border-reactor/60"
                />
              </label>
              <label className="block">
                <span className="mb-1 block font-mono text-[10px] uppercase tracking-wider text-slate-400">
                  expected stdout
                </span>
                <textarea
                  value={expectedStdout}
                  onChange={(e) => setExpectedStdout(e.target.value)}
                  rows={3}
                  spellCheck={false}
                  className="w-full rounded border border-hairline bg-[#06090D] p-2 font-mono text-[11.5px] text-slate-200 outline-none focus:border-reactor/60"
                />
              </label>
            </div>

            {/* Resource Limit Controls */}
            <div className="mt-3 grid grid-cols-3 gap-2.5">
              <label className="block rounded border border-hairline bg-[#0A0F16] px-2.5 py-1.5">
                <span className="block font-mono text-[9.5px] uppercase tracking-wider text-slate-500">
                  Time Limit (ms)
                </span>
                <input
                  type="number"
                  min={50}
                  max={30000}
                  value={timeLimitMs}
                  onChange={(e) => setTimeLimitMs(Number(e.target.value))}
                  className="mt-0.5 w-full bg-transparent font-mono text-xs font-semibold text-slate-100 outline-none"
                />
              </label>
              <label className="block rounded border border-hairline bg-[#0A0F16] px-2.5 py-1.5">
                <span className="block font-mono text-[9.5px] uppercase tracking-wider text-slate-500">
                  Memory Cap (MB)
                </span>
                <input
                  type="number"
                  min={8}
                  max={2048}
                  value={memoryLimitMb}
                  onChange={(e) => setMemoryLimitMb(Number(e.target.value))}
                  className="mt-0.5 w-full bg-transparent font-mono text-xs font-semibold text-slate-100 outline-none"
                />
              </label>
              <label className="block rounded border border-hairline bg-[#0A0F16] px-2.5 py-1.5">
                <span className="block font-mono text-[9.5px] uppercase tracking-wider text-slate-500">
                  Max PIDs
                </span>
                <input
                  type="number"
                  min={4}
                  max={256}
                  value={maxPids}
                  onChange={(e) => setMaxPids(Number(e.target.value))}
                  className="mt-0.5 w-full bg-transparent font-mono text-xs font-semibold text-slate-100 outline-none"
                />
              </label>
            </div>

            {apiError && (
              <div className="mt-3 rounded border border-breach/40 bg-red-950/30 px-3 py-2 font-mono text-[11px] text-red-200">
                {apiError}
              </div>
            )}

            {/* Primary Execution Controls */}
            <div className="mt-3.5 flex flex-wrap gap-2.5">
              <button
                type="button"
                onClick={handleExecute}
                disabled={executing || batchRunning}
                className="flex flex-1 items-center justify-center gap-2 rounded-md border border-reactor/70 bg-reactor/20 px-4 py-2.5 font-mono text-xs font-bold tracking-wider text-cyan-100 shadow-[0_0_20px_rgba(6,182,212,0.18)] transition hover:bg-reactor/30 disabled:cursor-not-allowed disabled:opacity-50"
              >
                {executing ? (
                  <Loader2 className="h-4 w-4 animate-spin" />
                ) : (
                  <Play className="h-4 w-4 fill-current" />
                )}
                [EXECUTE IN SANDBOX]
              </button>

              <button
                type="button"
                onClick={handleBatchStressTest}
                disabled={executing || batchRunning}
                className="flex items-center justify-center gap-2 rounded-md border border-hazard/60 bg-hazard/15 px-4 py-2.5 font-mono text-xs font-bold tracking-wider text-amber-200 transition hover:bg-hazard/25 disabled:cursor-not-allowed disabled:opacity-50"
              >
                {batchRunning ? (
                  <Loader2 className="h-4 w-4 animate-spin" />
                ) : (
                  <Zap className="h-4 w-4" />
                )}
                [RUN 16x RL BATCH STRESS TEST]
              </button>
            </div>
          </div>
        </section>

        {/* Right Pane — Shields, Verdict Result, Pool Grid */}
        <section className="space-y-3 lg:col-span-6">
          <ShieldCards lastResult={result} status={status} flashNonce={flashNonce} />
          <ResultCard result={result} memoryLimitMb={memoryLimitMb} running={executing} />
          <WorkerPoolPanel
            status={status}
            batchResult={batchResult}
            onInspectBatchJob={(job) => {
              setResult(job);
              setFlashNonce((n) => n + 1);
            }}
          />
        </section>
      </main>
    </div>
  );
};

export default App;
