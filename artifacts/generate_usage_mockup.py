from PIL import Image, ImageDraw, ImageFont
from pathlib import Path

SCALE = 2
W, H = 1600, 1200
OUT = Path(__file__).with_name("hourly-usage-realtime-mockup.png")
FONT_CN = "/System/Library/Fonts/Supplemental/Arial Unicode.ttf"
FONT_LATIN = "/System/Library/Fonts/SFNS.ttf"

img = Image.new("RGB", (W * SCALE, H * SCALE), "#F5F7FB")
d = ImageDraw.Draw(img)


def sc(v):
    return int(round(v * SCALE))


def box(coords):
    return tuple(sc(v) for v in coords)


def font(size, bold=False, latin=False):
    path = FONT_LATIN if latin else FONT_CN
    return ImageFont.truetype(path, sc(size))


def text(x, y, value, size=16, color="#172033", anchor="la", bold=False, latin=False):
    if any("\u4e00" <= char <= "\u9fff" for char in value):
        latin = False
    d.text((sc(x), sc(y)), value, font=font(size, bold, latin), fill=color, anchor=anchor)


def line(x1, y1, x2, y2, color="#E7EBF2", width=1):
    d.line(box((x1, y1, x2, y2)), fill=color, width=sc(width))


def rr(coords, radius=12, fill="#FFFFFF", outline=None, width=1):
    d.rounded_rectangle(box(coords), radius=sc(radius), fill=fill, outline=outline, width=sc(width))


def card(coords, radius=14):
    x1, y1, x2, y2 = coords
    rr((x1, y1 + 3, x2, y2 + 3), radius, "#E9EDF4")
    rr(coords, radius, "#FFFFFF")


def pill(x, y, w, h, label, active=False, color="#5B6474", dot=None):
    rr((x, y, x + w, y + h), h / 2, "#FFFFFF" if active else "#F7F8FB",
       "#8B5CF6" if active else "#E4E8EF", 1)
    tx = x + 14
    if dot:
        d.ellipse(box((x + 12, y + h / 2 - 4, x + 20, y + h / 2 + 4)), fill=dot)
        tx = x + 27
    text(tx, y + h / 2 + 0.5, label, 14, "#6D28D9" if active else color, "lm")


# Navigation
rr((0, 0, W, 72), 0, "#FFFFFF")
line(0, 71, W, 71)
d.ellipse(box((47, 24, 71, 48)), fill="#7C3AED")
d.ellipse(box((53, 29, 68, 44)), fill="#FFFFFF")
d.ellipse(box((58, 31, 72, 45)), fill="#22D3EE")
text(84, 29, "天启 AI 网关", 21, "#111827", "lm", True)
text(84, 53, "用户控制台", 12, "#8A93A3", "lm")
text(294, 37, "我的模型", 15, "#4B5563", "lm")
text(413, 37, "访问密钥", 15, "#4B5563", "lm")
text(532, 37, "额度与用量", 15, "#6D28D9", "lm", True)
line(523, 65, 610, 65, "#8B5CF6", 2)
rr((1324, 19, 1552, 55), 18, "#F8F7FC")
d.ellipse(box((1336, 27, 1352, 43)), fill="#10B981")
text(1362, 37, "kilgore@kilgore.trout", 13, "#4B5563", "lm", latin=True)

# Heading
text(48, 113, "额度与用量", 28, "#111827", "lm", True)
text(48, 149, "准实时监控 Token 与费用消耗，快速定位高峰时段", 14, "#7A8494", "lm")
pill(1304, 99, 248, 34, "效果图 · 数据仅为视觉示意", False, "#7A8494", "#F59E0B")

# Filters
text(48, 195, "统计范围", 14, "#667085", "lm")
pill(124, 177, 70, 36, "今日", True)
pill(202, 177, 102, 36, "近 24 小时")
pill(312, 177, 82, 36, "近 7 天")
pill(402, 177, 82, 36, "近 30 天")
rr((516, 177, 794, 213), 8, "#FFFFFF", "#E1E6EE")
text(534, 195, "2026/12/23  00:00  —  现在", 14, "#3E4757", "lm", latin=True)
pill(820, 177, 100, 36, "按小时", True)
pill(928, 177, 88, 36, "UTC+8")
rr((1168, 177, 1372, 213), 8, "#FFFFFF", "#DDD6FE")
d.ellipse(box((1184, 190, 1194, 200)), fill="#10B981")
text(1204, 195, "30 秒自动刷新", 14, "#6D28D9", "lm")
text(1340, 195, "⌄", 16, "#7C3AED", "lm")
rr((1384, 177, 1552, 213), 8, "#7C3AED")
text(1468, 195, "↻  立即刷新", 14, "#FFFFFF", "mm")

# Summary cards
cards = [
    (48, "请求数", "1,286", "成功率 99.8% · 进行中 2 笔", "#2563EB"),
    (431, "已确认 Token", "49.1 万", "输入 8.3 万 · 输出 1.5 万", "#7C3AED"),
    (814, "缓存命中率", "82.6%", "缓存读取 39.3 万 · 缺失 0 笔", "#0891B2"),
    (1197, "实际扣费（CNY）", "¥0.2500", "预留 ¥0.0100 · 未结算 1 笔", "#059669"),
]
for x, label, value, note, accent in cards:
    card((x, 237, x + 355, 361))
    rr((x + 22, 257, x + 27, 279), 2.5, accent)
    text(x + 39, 268, label, 14, "#667085", "lm")
    text(x + 22, 310, value, 31, "#151B2C", "lm", True, latin=True)
    text(x + 22, 343, note, 12.5, "#8A93A3", "lm")

# Shared chart settings
plot_left, plot_right = 108, 1528
plot_width = plot_right - plot_left
step = plot_width / 24
bar_w = 27
hours = list(range(24))
token_values = [12, 18, 15, 32, 24, 46, 62, 78, 118, 86] + [0] * 14
fees = [0.008, 0.012, 0.009, 0.021, 0.014, 0.028, 0.035, 0.041, 0.050, 0.032] + [0] * 14
current = 9


def x_for_hour(hour):
    return plot_left + step * hour + step / 2


def chart_grid(top, bottom, max_value, labels, unit=""):
    for i, label in enumerate(labels):
        y = bottom - (bottom - top) * i / (len(labels) - 1)
        line(plot_left, y, plot_right, y, "#EDF0F5")
        text(88, y, label + unit, 12, "#98A1B1", "rm", latin=True)


def x_labels(y):
    for h in [0, 3, 6, 9, 12, 15, 18, 21]:
        text(x_for_hour(h), y, f"{h:02d}:00", 11.5, "#8B95A6", "mm", latin=True)


# Token chart
card((48, 385, 1552, 729))
text(74, 418, "Token 消耗趋势", 18, "#1D2638", "lm", True)
pill(253, 400, 102, 32, "已确认用量", False, "#6D28D9")
text(375, 418, "每小时堆叠构成，悬停查看明细", 12.5, "#929BAD", "lm")
# Legend
legend = [(1112, "非缓存输入", "#38BDF8"), (1240, "缓存读取", "#8B5CF6"), (1368, "输出", "#F59E0B")]
for x, label, color in legend:
    rr((x, 410, x + 12, 422), 3, color)
    text(x + 20, 417, label, 12.5, "#687386", "lm")

chart_top, chart_bottom = 464, 660
chart_grid(chart_top, chart_bottom, 120, ["0", "3 万", "6 万", "9 万", "12 万"])
# Current-hour band
rr((x_for_hour(current) - step / 2 + 2, chart_top - 6,
    x_for_hour(current) + step / 2 - 2, chart_bottom + 28), 8, "#FAF8FF")
for h in hours:
    total = token_values[h]
    if total <= 0:
        continue
    height = (chart_bottom - chart_top) * total / 120
    y_top = chart_bottom - height
    x = x_for_hour(h) - bar_w / 2
    cache = total * 0.80
    inp = total * 0.17
    output = total - cache - inp
    out_h = height * output / total
    in_h = height * inp / total
    cache_h = height - out_h - in_h
    rr((x, y_top, x + bar_w, y_top + out_h + 1), 3, "#F59E0B")
    d.rectangle(box((x, y_top + out_h, x + bar_w, y_top + out_h + in_h)), fill="#38BDF8")
    rr((x, y_top + out_h + in_h - 1, x + bar_w, chart_bottom), 3, "#8B5CF6")
    if h == current:
        rr((x - 4, y_top - 5, x + bar_w + 4, chart_bottom + 2), 5, None, "#C4B5FD", 1)
        pill(x - 23, y_top - 40, 76, 26, "更新中", True, "#6D28D9", "#10B981")
x_labels(688)
text(1518, 418, "当前小时", 12, "#7C3AED", "rm")
d.ellipse(box((1498, 412, 1506, 420)), fill="#10B981")

# Fee chart
card((48, 753, 1552, 1097))
text(74, 786, "费用消耗趋势", 18, "#1D2638", "lm", True)
text(225, 786, "仅统计实际扣费，不含预留金额", 12.5, "#929BAD", "lm")
pill(1278, 770, 72, 32, "CNY", True)
pill(1358, 770, 72, 32, "USD")
text(1518, 786, "不换汇", 12, "#929BAD", "rm")

fee_top, fee_bottom = 828, 1028
chart_grid(fee_top, fee_bottom, 0.06, ["¥0", "¥0.02", "¥0.04", "¥0.06"])
rr((x_for_hour(current) - step / 2 + 2, fee_top - 6,
    x_for_hour(current) + step / 2 - 2, fee_bottom + 28), 8, "#F5FCF9")
for h in hours:
    value = fees[h]
    if value <= 0:
        continue
    height = (fee_bottom - fee_top) * value / 0.06
    x = x_for_hour(h) - bar_w / 2
    y_top = fee_bottom - height
    rr((x, y_top, x + bar_w, fee_bottom), 4, "#34D399" if h != current else "#10B981")
    # subtle cap
    rr((x, y_top, x + bar_w, y_top + 5), 3, "#6EE7B7")
x_labels(1056)

# Tooltip on fee current hour
x9 = x_for_hour(current)
tip_x, tip_y, tip_w, tip_h = x9 - 137, 814, 274, 126
rr((tip_x, tip_y + 3, tip_x + tip_w, tip_y + tip_h + 3), 12, "#DDE4ED")
rr((tip_x, tip_y, tip_x + tip_w, tip_y + tip_h), 12, "#FFFFFF", "#E5E7EB")
text(tip_x + 16, tip_y + 22, "2026-12-23 09:00–10:00", 12.5, "#374151", "lm", latin=True)
pill(tip_x + 196, tip_y + 8, 60, 24, "进行中", False, "#6D28D9", "#10B981")
text(tip_x + 16, tip_y + 59, "实际扣费", 12, "#7B8494", "lm")
text(tip_x + tip_w - 16, tip_y + 59, "¥0.0320", 15, "#059669", "rm", True, latin=True)
text(tip_x + 16, tip_y + 84, "已确认 Token", 12, "#7B8494", "lm")
text(tip_x + tip_w - 16, tip_y + 84, "8.6 万", 13, "#374151", "rm")
text(tip_x + 16, tip_y + 109, "数据截至 09:20:25", 11.5, "#9AA3B2", "lm", latin=True)

# Footer status
d.ellipse(box((50, 1132, 60, 1142)), fill="#10B981")
text(70, 1137, "最后刷新 09:20:30", 12.5, "#667085", "lm", latin=True)
text(224, 1137, "·", 12, "#B0B7C3", "lm")
text(240, 1137, "数据截至 09:20:25（UTC+8）", 12.5, "#667085", "lm")
text(520, 1137, "·", 12, "#B0B7C3", "lm")
text(536, 1137, "Token 为已确认用量，费用为实际扣费；进行中与未结算数据单独展示", 12.5, "#7D8797", "lm")
text(1552, 1137, "页面转入后台后暂停刷新", 12, "#98A1B1", "rm")

img = img.resize((W, H), Image.Resampling.LANCZOS)
img.save(OUT, quality=95)
print(OUT)
