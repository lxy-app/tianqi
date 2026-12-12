interface DateTimeTextProps {
  value: string | null | undefined;
}

export function DateTimeText({ value }: DateTimeTextProps) {
  if (!value) {
    return <>—</>;
  }

  const date = new Date(value);
  if (Number.isNaN(date.getTime())) {
    return <>{value}</>;
  }

  return <time dateTime={value}>{date.toLocaleString('zh-CN')}</time>;
}
