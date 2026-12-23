import { formatDateTime } from '../format';

interface DateTimeTextProps {
  value: string | null | undefined;
}

export function DateTimeText({ value }: DateTimeTextProps) {
  if (!value) return <>—</>;
  return <time dateTime={value}>{formatDateTime(value)}</time>;
}
