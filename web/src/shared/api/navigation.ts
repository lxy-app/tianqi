const DEFAULT_RETURN_TO = '/admin/overview';

export function getCurrentReturnTo() {
  return `${window.location.pathname}${window.location.search}${window.location.hash}`;
}

export function buildLoginUrl(returnTo: string) {
  const safeReturnTo =
    returnTo.startsWith('/') && !returnTo.startsWith('//')
      ? returnTo
      : DEFAULT_RETURN_TO;
  return `/auth/login?return_to=${encodeURIComponent(safeReturnTo)}`;
}

export function redirectToLogin(returnTo = getCurrentReturnTo()) {
  window.location.assign(buildLoginUrl(returnTo));
}
