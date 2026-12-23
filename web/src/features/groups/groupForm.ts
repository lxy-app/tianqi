const groupNameEncoder = new TextEncoder();

/**
 * Mirrors backend validate_group_name: trim, non-empty, <= 100 UTF-8 bytes and
 * no Unicode control (Cc) characters. Returns an error message or undefined.
 */
export function validateGroupName(name: string): string | undefined {
  const trimmed = name.trim();
  if (!trimmed) return '请输入组名称。';
  if (groupNameEncoder.encode(trimmed).length > 100) {
    return '组名称不能超过 100 字节（UTF-8）。';
  }
  if (/\p{Cc}/u.test(trimmed)) {
    return '组名称不能包含控制字符。';
  }
  return undefined;
}

export function sameIdSet(
  left: readonly string[],
  right: readonly string[],
): boolean {
  if (left.length !== right.length) return false;
  const rightSet = new Set(right);
  return left.every((id) => rightSet.has(id));
}

export function mergeUniqueIds(
  base: readonly string[],
  added: readonly string[],
): string[] {
  const seen = new Set(base);
  const merged = [...base];
  for (const id of added) {
    if (!seen.has(id)) {
      seen.add(id);
      merged.push(id);
    }
  }
  return merged;
}
