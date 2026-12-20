import { useCallback, useEffect, useMemo, useState } from 'react';
import type { PropsWithChildren } from 'react';
import { ThemeContext } from './theme-context';
import type { ResolvedTheme } from './theme-context';

const themeStorageKey = 'tianqi.theme';
const legacyThemeStorageKey = 'tianqu.theme';
const darkSchemeQuery = '(prefers-color-scheme: dark)';

type ThemePreference = ResolvedTheme | 'system';

function readThemePreference(): ThemePreference {
  try {
    const stored = window.localStorage.getItem(themeStorageKey);
    if (stored === 'light' || stored === 'dark') return stored;
    const legacy = window.localStorage.getItem(legacyThemeStorageKey);
    if (legacy === 'light' || legacy === 'dark') {
      try {
        window.localStorage.setItem(themeStorageKey, legacy);
        window.localStorage.removeItem(legacyThemeStorageKey);
      } catch {
        // The legacy value remains readable when storage migration is unavailable.
      }
      return legacy;
    }
    return 'system';
  } catch {
    return 'system';
  }
}

function readSystemTheme(): ResolvedTheme {
  return window.matchMedia(darkSchemeQuery).matches ? 'dark' : 'light';
}

export function ThemeProvider({ children }: PropsWithChildren) {
  const [preference, setPreference] =
    useState<ThemePreference>(readThemePreference);
  const [systemTheme, setSystemTheme] = useState<ResolvedTheme>(readSystemTheme);
  const theme = preference === 'system' ? systemTheme : preference;

  useEffect(() => {
    const query = window.matchMedia(darkSchemeQuery);
    const updateSystemTheme = () => {
      setSystemTheme(query.matches ? 'dark' : 'light');
    };
    updateSystemTheme();
    query.addEventListener('change', updateSystemTheme);
    return () => query.removeEventListener('change', updateSystemTheme);
  }, []);

  useEffect(() => {
    const root = document.documentElement;
    root.dataset.theme = theme;
    root.style.colorScheme = theme;
    const favicon = document.getElementById('app-favicon');
    if (favicon) {
      favicon.setAttribute(
        'href',
        theme === 'dark' ? '/Tianqi-Dark.png' : '/Tianqi-Light.png',
      );
    }
  }, [theme]);

  const toggleTheme = useCallback(() => {
    const next: ResolvedTheme = theme === 'dark' ? 'light' : 'dark';
    setPreference(next);
    try {
      window.localStorage.setItem(themeStorageKey, next);
      window.localStorage.removeItem(legacyThemeStorageKey);
    } catch {
      // Storage is optional; the in-memory preference still works.
    }
  }, [theme]);

  const value = useMemo(
    () => ({ theme, toggleTheme }),
    [theme, toggleTheme],
  );

  return (
    <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>
  );
}
