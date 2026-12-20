import { useTheme } from './theme-context';

interface BrandMarkProps {
  className?: string;
  size?: number;
}

export function BrandMark({ className, size = 36 }: BrandMarkProps) {
  const { theme } = useTheme();
  const logoClass = className ? `brand-mark ${className}` : 'brand-mark';

  return (
    <img
      className={logoClass}
      src={theme === 'dark' ? '/TianQi-Dark.png' : '/TianQi-Light.png'}
      alt=""
      width={size}
      height={size}
      aria-hidden="true"
      draggable={false}
    />
  );
}
