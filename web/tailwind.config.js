/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  theme: {
    extend: {
      colors: {
        obsidian: '#080B0F',
        slatepanel: '#10161E',
        slateelevated: '#141C26',
        hairline: '#1E2A38',
        reactor: '#06B6D4',
        hazard: '#F59E0B',
        breach: '#EF4444',
        verified: '#10B981',
      },
      fontFamily: {
        sans: ['Inter', 'ui-sans-serif', 'system-ui', 'sans-serif'],
        mono: ['JetBrains Mono', 'ui-monospace', 'SFMono-Regular', 'Menlo', 'monospace'],
      },
      keyframes: {
        shieldFlashAmber: {
          '0%, 100%': { boxShadow: '0 0 0 0 rgba(245, 158, 11, 0)', borderColor: '#F59E0B' },
          '50%': { boxShadow: '0 0 24px 2px rgba(245, 158, 11, 0.45)', borderColor: '#FCD34D' },
        },
        shieldFlashCrimson: {
          '0%, 100%': { boxShadow: '0 0 0 0 rgba(239, 68, 68, 0)', borderColor: '#EF4444' },
          '50%': { boxShadow: '0 0 26px 2px rgba(239, 68, 68, 0.5)', borderColor: '#FCA5A5' },
        },
        scanPulse: {
          '0%, 100%': { opacity: '0.45' },
          '50%': { opacity: '1' },
        },
      },
      animation: {
        'shield-amber': 'shieldFlashAmber 1s ease-in-out 3',
        'shield-crimson': 'shieldFlashCrimson 0.9s ease-in-out 3',
        'scan-pulse': 'scanPulse 1.6s ease-in-out infinite',
      },
    },
  },
  plugins: [],
};
