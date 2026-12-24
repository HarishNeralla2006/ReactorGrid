import React, { useMemo, useRef } from 'react';
import type { Language } from '../types';

interface CodeEditorProps {
  value: string;
  onChange: (next: string) => void;
  language: Language;
}

const KEYWORDS: Record<Language, Set<string>> = {
  CPP: new Set([
    'alignas', 'auto', 'bool', 'break', 'case', 'catch', 'char', 'class', 'const',
    'constexpr', 'continue', 'default', 'delete', 'do', 'double', 'else', 'enum',
    'explicit', 'false', 'float', 'for', 'if', 'inline', 'int', 'long', 'namespace',
    'new', 'nullptr', 'operator', 'private', 'public', 'return', 'short', 'signed',
    'sizeof', 'static', 'struct', 'switch', 'template', 'this', 'throw', 'true',
    'try', 'typedef', 'typename', 'unsigned', 'using', 'virtual', 'void', 'volatile',
    'while',
  ]),
  PYTHON: new Set([
    'and', 'as', 'assert', 'async', 'await', 'break', 'class', 'continue', 'def',
    'del', 'elif', 'else', 'except', 'False', 'finally', 'for', 'from', 'global',
    'if', 'import', 'in', 'is', 'lambda', 'None', 'nonlocal', 'not', 'or', 'pass',
    'raise', 'return', 'True', 'try', 'while', 'with', 'yield',
  ]),
  RUST: new Set([
    'as', 'async', 'await', 'break', 'const', 'continue', 'crate', 'dyn', 'else',
    'enum', 'extern', 'false', 'fn', 'for', 'if', 'impl', 'in', 'let', 'loop',
    'match', 'mod', 'move', 'mut', 'pub', 'ref', 'return', 'self', 'Self', 'static',
    'struct', 'super', 'trait', 'true', 'type', 'unsafe', 'use', 'where', 'while',
  ]),
};

const TYPES: Record<Language, Set<string>> = {
  CPP: new Set(['int64_t', 'uint64_t', 'int32_t', 'uint32_t', 'size_t', 'string', 'vector', 'std', 'cin', 'cout', 'ios']),
  PYTHON: new Set(['int', 'str', 'list', 'dict', 'set', 'deque', 'bytearray', 'OSError', 'SystemExit', 'range', 'len', 'print', 'map']),
  RUST: new Set(['i32', 'i64', 'u32', 'u64', 'usize', 'isize', 'bool', 'String', 'Vec', 'Option', 'Result', 'Some', 'None', 'Ok', 'Err', 'io', 'Read']),
};

function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;');
}

function highlightCode(code: string, language: Language): string {
  const kw = KEYWORDS[language];
  const ty = TYPES[language];
  const lineComment = language === 'PYTHON' ? '#' : '//';
  const lines = code.split('\n');

  return lines
    .map((line) => {
      if (language === 'CPP' && line.trimStart().startsWith('#')) {
        return `<span class="tok-pre">${escapeHtml(line)}</span>`;
      }
      let out = '';
      let i = 0;
      while (i < line.length) {
        // Line comment
        if (line.startsWith(lineComment, i)) {
          out += `<span class="tok-cmt">${escapeHtml(line.slice(i))}</span>`;
          break;
        }
        // String literal (single or double quotes)
        if (line[i] === '"' || line[i] === "'") {
          const quote = line[i];
          let j = i + 1;
          while (j < line.length) {
            if (line[j] === '\\') {
              j += 2;
              continue;
            }
            if (line[j] === quote) {
              j += 1;
              break;
            }
            j += 1;
          }
          out += `<span class="tok-str">${escapeHtml(line.slice(i, j))}</span>`;
          i = j;
          continue;
        }
        // Number
        if (/[0-9]/.test(line[i]) && (i === 0 || !/[A-Za-z_]/.test(line[i - 1]))) {
          let j = i;
          while (j < line.length && /[0-9a-fA-FxX._]/.test(line[j])) j += 1;
          out += `<span class="tok-num">${escapeHtml(line.slice(i, j))}</span>`;
          i = j;
          continue;
        }
        // Identifier / keyword / type
        if (/[A-Za-z_]/.test(line[i])) {
          let j = i;
          while (j < line.length && /[A-Za-z0-9_]/.test(line[j])) j += 1;
          const word = line.slice(i, j);
          if (kw.has(word)) {
            out += `<span class="tok-kw">${escapeHtml(word)}</span>`;
          } else if (ty.has(word)) {
            out += `<span class="tok-type">${escapeHtml(word)}</span>`;
          } else if (j < line.length && line[j] === '(') {
            out += `<span class="tok-fn">${escapeHtml(word)}</span>`;
          } else {
            out += escapeHtml(word);
          }
          i = j;
          continue;
        }
        out += escapeHtml(line[i]);
        i += 1;
      }
      return out || ' ';
    })
    .join('\n');
}

export const CodeEditor: React.FC<CodeEditorProps> = ({ value, onChange, language }) => {
  const preRef = useRef<HTMLPreElement>(null);
  const gutterRef = useRef<HTMLDivElement>(null);

  const linesCount = useMemo(() => Math.max(1, value.split('\n').length), [value]);
  const highlighted = useMemo(() => highlightCode(value, language), [value, language]);

  const handleScroll = (e: React.UIEvent<HTMLTextAreaElement>) => {
    const el = e.currentTarget;
    if (preRef.current) {
      preRef.current.scrollTop = el.scrollTop;
      preRef.current.scrollLeft = el.scrollLeft;
    }
    if (gutterRef.current) {
      gutterRef.current.scrollTop = el.scrollTop;
    }
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === 'Tab') {
      e.preventDefault();
      const target = e.currentTarget;
      const start = target.selectionStart;
      const end = target.selectionEnd;
      const indent = '    ';
      const next = value.slice(0, start) + indent + value.slice(end);
      onChange(next);
      requestAnimationFrame(() => {
        target.selectionStart = target.selectionEnd = start + indent.length;
      });
    }
  };

  return (
    <div className="relative flex h-[310px] overflow-hidden rounded-md border border-hairline bg-[#06090D] font-mono text-[12.5px] leading-[1.55]">
      <div
        ref={gutterRef}
        aria-hidden="true"
        className="select-none overflow-hidden border-r border-hairline bg-[#0A0F16] px-2.5 py-3 text-right text-slate-600"
      >
        {Array.from({ length: linesCount }, (_, i) => (
          <div key={i} className="leading-[1.55]">
            {i + 1}
          </div>
        ))}
      </div>
      <div className="relative flex-1 overflow-hidden">
        <pre
          ref={preRef}
          aria-hidden="true"
          className="pointer-events-none m-0 h-full w-full overflow-hidden whitespace-pre p-3 text-slate-200"
          dangerouslySetInnerHTML={{ __html: highlighted + '\n' }}
        />
        <textarea
          value={value}
          onChange={(e) => onChange(e.target.value)}
          onScroll={handleScroll}
          onKeyDown={handleKeyDown}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          className="absolute inset-0 m-0 h-full w-full resize-none overflow-auto whitespace-pre bg-transparent p-3 text-transparent caret-cyan-400 outline-none selection:bg-cyan-500/25"
        />
      </div>
    </div>
  );
};
