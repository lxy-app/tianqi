import '@testing-library/jest-dom/vitest';
import { cleanup } from '@testing-library/react';
import { afterEach, vi } from 'vitest';

interface MockMediaQueryState {
  mql: MediaQueryList;
  matches: boolean;
  listeners: Set<EventListenerOrEventListenerObject>;
}

const mediaQueryStates = new Set<MockMediaQueryState>();
let mockViewportWidth: number | null = null;

function matchesViewport(query: string) {
  if (mockViewportWidth === null) {
    return false;
  }

  const minWidth = query.match(/\(min-width:\s*([\d.]+)px\)/);
  const maxWidth = query.match(/\(max-width:\s*([\d.]+)px\)/);
  if (!minWidth && !maxWidth) {
    return false;
  }

  return (
    (!minWidth || mockViewportWidth >= Number(minWidth[1])) &&
    (!maxWidth || mockViewportWidth <= Number(maxWidth[1]))
  );
}

function createMediaQueryList(query: string): MediaQueryList {
  const state = {
    matches: matchesViewport(query),
    listeners: new Set<EventListenerOrEventListenerObject>(),
  } as MockMediaQueryState;

  const mql = {
    get matches() {
      return state.matches;
    },
    media: query,
    onchange: null,
    addListener: (listener: EventListenerOrEventListenerObject | null) => {
      if (listener) state.listeners.add(listener);
    },
    removeListener: (listener: EventListenerOrEventListenerObject | null) => {
      if (listener) state.listeners.delete(listener);
    },
    addEventListener: (
      type: string,
      listener: EventListenerOrEventListenerObject | null,
    ) => {
      if (type === 'change' && listener) state.listeners.add(listener);
    },
    removeEventListener: (
      type: string,
      listener: EventListenerOrEventListenerObject | null,
    ) => {
      if (type === 'change' && listener) state.listeners.delete(listener);
    },
    dispatchEvent: (event: Event) => {
      for (const listener of state.listeners) {
        if (typeof listener === 'function') {
          listener.call(mql, event);
        } else {
          listener.handleEvent(event);
        }
      }
      mql.onchange?.call(mql, event as MediaQueryListEvent);
      return !event.defaultPrevented;
    },
  } as MediaQueryList;

  state.mql = mql;
  mediaQueryStates.add(state);
  return mql;
}

export function setMockViewportWidth(width: number) {
  mockViewportWidth = width;

  for (const state of mediaQueryStates) {
    const matches = matchesViewport(state.mql.media);
    if (matches === state.matches) continue;

    state.matches = matches;
    const event = new Event('change');
    Object.defineProperties(event, {
      matches: { value: matches },
      media: { value: state.mql.media },
    });
    state.mql.dispatchEvent(event);
  }
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  mediaQueryStates.clear();
  mockViewportWidth = null;
});

Object.defineProperty(window, 'matchMedia', {
  configurable: true,
  writable: true,
  value: (query: string): MediaQueryList => createMediaQueryList(query),
});

const originalGetComputedStyle = window.getComputedStyle.bind(window);
Object.defineProperty(window, 'getComputedStyle', {
  configurable: true,
  value: (element: Element) => originalGetComputedStyle(element),
});

class ResizeObserverMock {
  observe() {}

  unobserve() {}

  disconnect() {}
}

Object.defineProperty(globalThis, 'ResizeObserver', {
  configurable: true,
  writable: true,
  value: ResizeObserverMock,
});
