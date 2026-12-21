#!/usr/bin/env python3
"""Generate the deterministic synthetic dataset for the Jieba Chinese re-evaluation.

All sentences, terms, aliases and near forms are self-authored synthetic data.
No transcript, audio, token, session id, or private text is read or written.

The dataset is sealed: manifest.json records SHA-256 hashes for every file and
splits inputs from answers so the extraction binary never receives expected
mappings. Validation and test splits are isolated by term family, alias/near
form and sentence template family.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import random
import re
import sys
from pathlib import Path

DEFAULT_SEED = 20261221
GENERATOR = "scripts/generate_jieba_reeval.py"
SUITES = ("validation", "test")

# ---------------------------------------------------------------------------
# Chinese term families (5 strata x 20 everyday + 20 technical = 200 families)
# ---------------------------------------------------------------------------

ZH_TERMS: dict[str, dict[str, list[str]]] = {
    "homophone": {
        "everyday": [
            "天气", "散步", "学校", "孩子", "故事", "公园", "周末", "晚饭", "房间", "窗户",
            "冰箱", "牛奶", "报销", "会议", "时间", "地点", "超市", "购物", "蔬菜", "水果",
        ],
        "technical": [
            "向量", "数据库", "分布式", "事务", "配置", "管理", "系统", "安装", "插件", "终端",
            "测试", "调试", "记录", "文档", "项目", "服务", "网络", "接口", "路径", "参数",
        ],
    },
    "missing_extra": {
        "everyday": [
            "洗手间", "菜市场", "图书馆", "公交车", "地铁站", "早餐店", "水果摊", "便利店",
            "快递员", "收银台", "停车位", "电影院", "音乐厅", "游泳馆", "健身房", "幼儿园",
            "大礼堂", "办公室", "候车室", "阅览室",
        ],
        "technical": [
            "编译器", "解释器", "虚拟机", "容器镜像", "配置中心", "状态机", "工作流", "定时任务",
            "消息队列", "线程池", "内存池", "缓冲区", "连接池", "索引结构", "查询引擎", "解析器",
            "调度器", "路由器", "交换机", "防火墙",
        ],
    },
    "boundary": {
        "everyday": [
            "城市公园", "社区医院", "学校食堂", "家庭餐厅", "周末集市", "节日礼物", "儿童乐园",
            "社区超市", "公交车站", "地铁入口", "机场大巴", "酒店前台", "旅行背包", "快递包裹",
            "超市收银", "水果礼盒", "早餐食谱", "晚餐菜单", "洗衣服务", "停车管理",
        ],
        "technical": [
            "分布式事务", "信息检索", "搜索引擎", "数据仓库", "数据湖仓", "特征工程", "模型训练",
            "参数调优", "服务网格", "配置管理", "日志分析", "性能监控", "异常检测", "链路追踪",
            "灰度发布", "蓝绿部署", "负载均衡", "缓存代理", "消息网关", "权限认证",
        ],
    },
    "long_compound": {
        "everyday": [
            "社区周末集市广场", "城市公交总站候车室", "儿童绘本阅读活动室", "学校图书借阅服务台",
            "家庭周末聚餐菜单", "社区便民服务中心", "菜市场生鲜采购区", "超市收银结账通道",
            "地铁站自动售票机", "机场行李托运柜台", "酒店前台入住登记", "旅行背包整理清单",
            "快递包裹代收站点", "水果礼盒包装摊位", "早餐食谱营养搭配", "晚餐菜单食材准备",
            "洗衣服务上门取送", "停车管理收费标准", "公园散步路线地图", "医院药房取药窗口",
        ],
        "technical": [
            "分布式事务管理器", "向量数据库索引结构", "关系数据库查询引擎", "持续集成流水线配置",
            "容器编排调度平台", "服务网格流量治理", "消息队列消费确认", "对象存储分片上传",
            "分布式缓存淘汰策略", "配置中心动态推送", "注册中心健康检查", "网关路由负载均衡",
            "日志聚合检索系统", "链路追踪采样策略", "指标监控告警规则", "灰度发布回滚策略",
            "权限认证身份校验", "事务隔离锁等待", "主从复制延迟监控", "分库分表路由规则",
        ],
    },
    "multi_edit": {
        "everyday": [
            "早餐铺", "快递单", "洗手台", "图书室", "音乐盒", "游泳衣", "候车厅", "实验楼",
            "宿舍楼", "教学楼", "停车牌", "收银员", "水果店", "地铁票", "公交卡", "电影票",
            "门票夹", "雨伞架", "茶杯垫", "钥匙扣",
        ],
        "technical": [
            "服务器", "客户端", "浏览器", "编辑器", "文件夹", "压缩包", "注册表", "依赖项",
            "版本号", "更新包", "安装包", "日志表", "监控项", "指标卡", "告警器", "缓存键",
            "索引页", "查询句", "事务号", "权限表",
        ],
    },
}

# Near-sound / near-form Chinese characters used only to build synthetic typos.
HOMOPHONES: dict[str, list[str]] = {
    "天": ["田", "添"], "气": ["器", "汽"], "散": ["三", "伞"], "步": ["部", "布"],
    "学": ["雪", "血"], "校": ["笑", "效"], "孩": ["海", "害"], "子": ["字", "自"],
    "故": ["古", "谷"], "事": ["是", "式", "市"], "公": ["工", "功"], "园": ["圆", "源"],
    "周": ["州", "舟"], "末": ["莫", "默"], "晚": ["万", "碗"], "饭": ["范", "犯"],
    "房": ["防", "访"], "间": ["建", "见"], "窗": ["床", "创"], "户": ["互", "护"],
    "冰": ["兵", "饼"], "箱": ["香", "乡"], "牛": ["扭", "纽"], "奶": ["乃", "耐"],
    "报": ["抱", "暴"], "销": ["消", "笑"], "会": ["回", "汇"], "议": ["义", "艺"],
    "时": ["事", "是"], "地": ["第", "弟"], "点": ["店", "电"], "超": ["朝", "潮"],
    "市": ["式", "世"], "购": ["够", "构"], "物": ["务", "误"], "蔬": ["书", "树"],
    "菜": ["才", "财"], "水": ["谁", "睡"], "果": ["国", "过"], "向": ["象", "像"],
    "量": ["亮", "梁"], "数": ["树", "术"], "据": ["剧", "聚"], "库": ["酷", "裤"],
    "分": ["份", "纷"], "布": ["步", "部"], "式": ["事", "是"], "务": ["物", "误"],
    "配": ["佩", "培"], "置": ["制", "至"], "管": ["馆", "官"], "理": ["里", "力"],
    "系": ["细", "戏"], "统": ["同", "通"], "安": ["按", "案"], "装": ["壮", "庄"],
    "插": ["查", "叉"], "件": ["建", "见"], "终": ["中", "钟"], "端": ["短", "段"],
    "测": ["侧", "策"], "试": ["事", "世"], "调": ["条", "跳"], "记": ["纪", "计"],
    "录": ["路", "陆"], "文": ["闻", "问"], "档": ["当", "党"], "项": ["向", "象"],
    "目": ["木", "母"], "服": ["福", "符"], "网": ["往", "望"], "络": ["落", "洛"],
    "接": ["结", "街"], "口": ["扣", "寇"], "路": ["录", "鹿"], "径": ["经", "静"],
    "参": ["餐", "残"], "铺": ["普", "浦"], "快": ["块", "筷"], "递": ["第", "地"],
    "单": ["但", "蛋"], "洗": ["喜", "细"], "手": ["首", "守"], "台": ["抬", "太"],
    "图": ["途", "土"], "书": ["树", "术"], "室": ["是", "式"], "音": ["因", "银"],
    "乐": ["热", "月"], "盒": ["和", "河"], "游": ["油", "邮"], "泳": ["勇", "用"],
    "衣": ["医", "一"], "候": ["后", "厚"], "车": ["扯", "撤"], "厅": ["听", "停"],
    "实": ["时", "识"], "验": ["言", "研"], "楼": ["漏", "露"], "宿": ["速", "塑"],
    "舍": ["社", "射"], "教": ["叫", "交"], "停": ["听", "亭"], "牌": ["排", "拍"],
    "收": ["手", "首"], "银": ["因", "印"], "员": ["圆", "元"], "店": ["电", "点"],
    "铁": ["贴", "帖"], "票": ["飘", "漂"], "卡": ["咖", "喀"], "影": ["应", "硬"],
    "门": ["们", "闷"], "夹": ["家", "加"], "雨": ["语", "与"], "伞": ["三", "散"],
    "架": ["家", "价"], "茶": ["查", "差"], "杯": ["北", "背"], "垫": ["电", "店"],
    "钥": ["要", "药"], "匙": ["是", "时"], "扣": ["口", "寇"], "器": ["气", "汽"],
    "客": ["课", "刻"], "浏": ["留", "流"], "览": ["兰", "蓝"], "编": ["边", "变"],
    "辑": ["及", "级"], "压": ["亚", "牙"], "缩": ["索", "所"], "包": ["保", "报"],
    "注": ["住", "助"], "册": ["侧", "策"], "表": ["标", "别"], "依": ["衣", "医"],
    "赖": ["来", "菜"], "版": ["板", "半"], "本": ["笨", "奔"], "号": ["好", "浩"],
    "更": ["耕", "跟"], "新": ["心", "信"], "日": ["热", "入"], "志": ["制", "至"],
    "监": ["见", "建"], "控": ["空", "孔"], "指": ["纸", "只"], "标": ["表", "别"],
    "告": ["高", "搞"], "警": ["井", "景"], "缓": ["换", "欢"], "存": ["村", "寸"],
    "键": ["建", "见"], "索": ["锁", "所"], "引": ["隐", "印"], "页": ["夜", "业"],
    "查": ["茶", "差"], "询": ["寻", "巡"], "句": ["具", "巨"], "权": ["全", "泉"],
    "限": ["线", "现"], "编": ["边", "变"],
}

FORBIDDEN_CHARS = set("零〇一二三四五六七八九十百千万亿两兆壹贰叁肆伍陆柒捌玖拾佰仟不没别勿未非无莫")
HOMOPHONES = {
    key: [alt for alt in values if alt not in FORBIDDEN_CHARS]
    for key, values in HOMOPHONES.items()
    if [alt for alt in values if alt not in FORBIDDEN_CHARS]
}

# ---------------------------------------------------------------------------
# English-only term families (70 synthetic names, 20 validation + 50 test)
# ---------------------------------------------------------------------------

EN_TERMS = [
    "CloudRunner", "DataWeaver", "NetPilot", "CodeSage", "DeployMate", "TestForge",
    "LogBeacon", "TraceScout", "CacheKeeper", "QueueMaster", "TaskOrbit", "ModelCraft",
    "TrainPilot", "ServeDeck", "AuthShield", "SafetyVault", "SchemaDrift", "IndexPilot",
    "ShardRoute", "ReplicaSync", "LockGuard", "TicketBridge", "EventRelay", "StreamFlow",
    "BatchPilot", "QueryLens", "GraphScope", "MetricHub", "AlertDeck", "BackupDock",
    "RestoreKit", "SnapshotBox", "ImageForge", "ContainerPilot", "VolumeSync", "NetworkMesh",
    "FirewallDeck", "ProxyGate", "RouterLens", "GatewayKit", "BalanceNode", "HealthPing",
    "ServiceMap", "ConfigDeck", "PolicyGate", "AuditTrail", "ReportCraft", "InsightBox",
    "SearchLens", "RankPilot", "NotifyKit", "InboxDeck", "ChatMesh", "VoiceBridge",
    "VisionForge", "PixelCraft", "RenderDeck", "AudioMix", "VideoPilot", "StreamKit",
    "PlayerDeck", "StudioLens", "EditorKit", "CompilerCraft", "RuntimePilot", "PackageDeck",
    "DependencyGate", "VersionLens", "BranchKit", "MergeDeck",
]
assert len(EN_TERMS) == len(set(EN_TERMS)) == 70

# ---------------------------------------------------------------------------
# Mixed Chinese/English target names (130 families; 30 validation + 100 test)
# ---------------------------------------------------------------------------

PUBLIC_100 = [
    "Neovim", "Vim", "Emacs", "VS Code", "Sublime Text", "Cursor", "Obsidian", "Notion",
    "Jira", "Confluence", "Slack", "Discord", "GitHub", "GitLab", "Git", "Docker",
    "Kubernetes", "Podman", "Terraform", "Ansible", "Jenkins", "Linux", "macOS", "Windows",
    "Ubuntu", "Debian", "Fedora", "Arch Linux", "Bash", "Zsh", "PowerShell", "Python",
    "Rust", "Go", "Java", "JavaScript", "TypeScript", "Kotlin", "Swift", "Ruby", "PHP",
    "Elixir", "Erlang", "Haskell", "Scala", "C++", "C#", ".NET", "Node.js", "Deno", "Bun",
    "React", "Vue", "Angular", "Svelte", "Next.js", "Vite", "Webpack", "Tailwind",
    "PostgreSQL", "MySQL", "SQLite", "Redis", "MongoDB", "Kafka", "RabbitMQ", "Elasticsearch",
    "ClickHouse", "DuckDB", "AWS", "Azure", "Google Cloud", "Cloudflare", "Vercel", "Netlify",
    "Nginx", "Apache", "Prometheus", "Grafana", "Datadog", "Sentry", "Postman", "Figma",
    "Blender", "Unity", "Unreal Engine", "Godot", "FFmpeg", "OBS Studio", "PyTorch",
    "TensorFlow", "Jupyter", "Pandas", "OpenAI", "ChatGPT", "GPT", "Anthropic", "Claude",
    "Gemini", "Copilot",
]
EXTRA_SPACED_30 = [
    "Cloud Mesh", "Data Forge", "Task Flow", "Net Pulse", "Code Loom", "Log Lens",
    "Metric Deck", "Trace Map", "Config Hub", "Auth Gate", "Query Lab", "Cache Bay",
    "Queue Dock", "Pipeline Kit", "Model Yard", "Train Loop", "Serve Node", "Deploy Dock",
    "Backup Vault", "Restore Point", "Schema Sync", "Index Lane", "Shard Ring", "Replica Set",
    "Lock Box", "Ticket Vault", "Signal Gate", "Event Bus", "Stream Pipe", "Batch Yard",
]
# Drop very short public names to keep mixed forms meaningful.
_MIXED_BASE = [name for name in PUBLIC_100 if len(name) >= 4 and name not in {"Bash", "Zsh", "PHP"}]
# _MIXED_BASE has 89 names; add spaced names plus a few longer public names back.
_MIXED_EXTRA = [
    "Bash", "Zsh", "PHP", "Go", "C++", "C#", ".NET", "Vim", "AWS", "GPT",
    "Edge Mesh", "Flow Dock", "Grid Lens",
]
MIXED_TERMS = sorted(
    {"DotNet" if name == ".NET" else name for name in (_MIXED_BASE + _MIXED_EXTRA + EXTRA_SPACED_30)}
)
assert len(MIXED_TERMS) == 130, (len(_MIXED_BASE), len(MIXED_TERMS))
assert len(MIXED_TERMS) == len(set(MIXED_TERMS))

ZH_ALIAS_CHARS = [
    "阿", "安", "巴", "白", "班", "邦", "包", "保", "北", "贝", "本", "比", "边", "标",
    "波", "博", "布", "采", "参", "查", "常", "超", "朝", "车", "成", "城", "程", "持",
    "川", "创", "春", "词", "次", "达", "大", "打", "代", "丹", "当", "道", "德", "登",
    "迪", "地", "典", "电", "东", "动", "都", "度", "端", "对", "多", "恩", "法", "凡",
    "方", "飞", "菲", "分", "丰", "风", "福", "服", "府", "附", "复", "富", "改", "甘",
    "刚", "高", "歌", "格", "根", "工", "公", "古", "谷", "故", "关", "观", "光", "广",
    "归", "国", "果", "海", "含", "汉", "好", "合", "和", "河", "黑", "红", "湖", "户",
    "花", "华", "化", "怀", "欢", "环", "黄", "会", "汇", "活", "火", "机", "基", "吉",
    "集", "家", "加", "佳", "建", "江", "交", "教", "街", "节", "结", "解", "金", "近",
    "进", "京", "经", "景", "静", "九", "居", "具", "据", "聚", "军", "开", "康", "科",
    "可", "克", "空", "口", "快", "矿", "拉", "来", "蓝", "老", "乐", "类", "冷", "李",
    "理", "力", "立", "利", "连", "联", "良", "量", "列", "林", "临", "流", "六", "龙",
    "楼", "路", "录", "旅", "绿", "论", "罗", "落", "马", "买", "满", "美", "门", "米",
    "密", "面", "民", "明", "模", "母", "木", "目", "内", "南", "能", "年", "宁", "农",
    "女", "欧", "派", "盘", "配", "朋", "批", "平", "普", "期", "其", "企", "启", "气",
    "器", "前", "强", "桥", "巧", "青", "清", "情", "全", "权", "群", "然", "热", "人",
    "日", "容", "如", "入", "三", "色", "山", "商", "上", "少", "社", "设", "身", "深",
    "神", "声", "生", "省", "师", "时", "实", "识", "市", "式", "事", "室", "试", "收",
    "手", "首", "书", "数", "树", "水", "顺", "说", "思", "司", "四", "送", "速", "算",
    "所", "太", "谈", "特", "提", "体", "天", "条", "通", "同", "统", "头", "图", "土",
    "推", "外", "万", "网", "往", "望", "为", "温", "文", "问", "我", "西", "息", "希",
    "习", "系", "细", "下", "先", "现", "线", "相", "向", "项", "消", "小", "效", "校",
    "心", "新", "信", "行", "形", "性", "选", "学", "雪", "训", "压", "研", "言", "验",
    "阳", "样", "要", "点", "药", "也", "业", "叶", "一", "医", "仪", "移", "以", "义",
    "艺", "议", "因", "音", "引", "应", "英", "影", "用", "优", "由", "友", "有", "于",
    "语", "育", "元", "园", "圆", "源", "远", "愿", "约", "月", "越", "云", "运", "输",
    "在", "早", "造", "则", "增", "站", "张", "章", "长", "找", "照", "者", "这", "真",
    "争", "正", "证", "之", "知", "制", "度", "置", "中", "终", "种", "重", "州", "主",
    "住", "助", "专", "转", "装", "状", "准", "资", "字", "自", "总", "走", "组", "最",
    "作", "坐", "做",
]
ZH_ALIAS_CHARS = [c for c in ZH_ALIAS_CHARS if c not in FORBIDDEN_CHARS]


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------


class DatasetError(RuntimeError):
    pass


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def dump_json(data: object) -> str:
    return json.dumps(data, ensure_ascii=False, indent=2, sort_keys=True) + "\n"


def byte_range(text: str, sub: str) -> list[int]:
    start = text.find(sub)
    if start < 0 or text.find(sub, start + len(sub)) >= 0:
        raise DatasetError(f"expected exactly one occurrence of {sub!r} in {text!r}")
    return [len(text[:start].encode("utf-8")), len(text[: start + len(sub)].encode("utf-8"))]


def graphemes(text: str) -> list[str]:
    # Synthetic Chinese/ASCII text only; code point slicing is sufficient and
    # deterministic for the character classes used here.
    return list(text)


def make_unused(candidate: str, used: set[str], terms: set[str]) -> bool:
    if not candidate or candidate in used or candidate in terms:
        return False
    if any(c in FORBIDDEN_CHARS for c in candidate):
        return False
    return len(graphemes(candidate)) >= 2


def first_difference_pos(a: str, b: str) -> int:
    ga, gb = graphemes(a), graphemes(b)
    for i in range(min(len(ga), len(gb))):
        if ga[i] != gb[i]:
            return i
    return min(len(ga), len(gb)) - 1


def homophone_forms(term: str, used: set[str], terms: set[str]) -> list[str]:
    chars = graphemes(term)
    positions = [i for i, c in enumerate(chars) if c in HOMOPHONES]
    if not positions:
        raise DatasetError(f"no homophone position for {term}")
    last_err = None
    for pos in positions:
        alts = HOMOPHONES[chars[pos]]
        if len(alts) < 2:
            continue
        form1 = "".join(chars[:pos] + [alts[0]] + chars[pos + 1:])
        form2 = "".join(chars[:pos] + [alts[1]] + chars[pos + 1:])
        if make_unused(form1, used, terms) and make_unused(form2, used, terms) and form1 != form2:
            return [form1, form2]
        last_err = (term, form1, form2)
    # Fall back to different positions if a family collided.
    for i, p1 in enumerate(positions):
        for p2 in positions[i + 1:]:
            for a1 in HOMOPHONES[chars[p1]]:
                for a2 in HOMOPHONES[chars[p2]]:
                    form1 = "".join(chars[:p1] + [a1] + chars[p1 + 1:])
                    if not make_unused(form1, used, terms):
                        continue
                    form2 = "".join(chars[:p2] + [a2] + chars[p2 + 1:])
                    if form2 != form1 and make_unused(form2, used, terms):
                        return [form1, form2]
    raise DatasetError(f"cannot build homophone forms for {term}: {last_err}")


INSERT_CHARS = ["点", "子", "的", "了", "小", "大", "新", "老", "样", "些"]


def missing_extra_forms(term: str, used: set[str], terms: set[str], rng: random.Random) -> list[str]:
    chars = graphemes(term)
    if len(chars) < 3:
        raise DatasetError(f"missing_extra term too short: {term}")
    # form1: one internal character omitted (missing character).
    form1 = None
    for idx in [len(chars) // 2, 1, len(chars) - 1, 0]:
        candidate = "".join(chars[:idx] + chars[idx + 1:])
        if make_unused(candidate, used, terms):
            form1 = candidate
            break
    if form1 is None:
        raise DatasetError(f"cannot build deletion form for {term}")
    # form2: one spurious character inserted near the middle (extra character).
    form2 = None
    for idx in [len(chars) // 2, 1, len(chars) - 1]:
        for extra in INSERT_CHARS:
            candidate = "".join(chars[:idx] + [extra] + chars[idx:])
            if candidate != form1 and make_unused(candidate, used, terms):
                form2 = candidate
                break
        if form2:
            break
    if form2 is None:
        raise DatasetError(f"cannot build insertion form for {term}")
    _ = rng
    return [form1, form2]


def boundary_forms(term: str, used: set[str], terms: set[str]) -> list[str]:
    chars = graphemes(term)
    if len(chars) < 3:
        raise DatasetError(f"boundary term too short: {term}")
    boundary = len(chars) // 2
    # Prefer a near-boundary near-sound substitution or omission on each form.
    candidates: list[str] = []
    for pos in [boundary, boundary - 1, min(boundary + 1, len(chars) - 1), 0, len(chars) - 1]:
        if not (0 <= pos < len(chars)):
            continue
        if chars[pos] in HOMOPHONES:
            for alt in HOMOPHONES[chars[pos]]:
                candidates.append("".join(chars[:pos] + [alt] + chars[pos + 1:]))
        del_candidate = "".join(chars[:pos] + chars[pos + 1:])
        candidates.append(del_candidate)
    inserted: list[str] = []
    for extra in INSERT_CHARS[:4]:
        inserted.append("".join(chars[:boundary] + [extra] + chars[boundary:]))
    forms: list[str] = []
    for candidate in candidates + inserted:
        if make_unused(candidate, used, terms) and candidate not in forms:
            forms.append(candidate)
        if len(forms) == 2:
            return forms
    raise DatasetError(f"cannot build boundary forms for {term}")


def long_forms(term: str, used: set[str], terms: set[str]) -> list[str]:
    chars = graphemes(term)
    if len(chars) < 5:
        raise DatasetError(f"long compound too short: {term}")
    mid = len(chars) // 2
    positions = [mid, mid - 1, mid + 1, 1, len(chars) - 2, 0, len(chars) - 1]
    forms: list[str] = []
    for pos in positions:
        if not (0 <= pos < len(chars)):
            continue
        ch = chars[pos]
        if ch in HOMOPHONES:
            for alt in HOMOPHONES[ch]:
                candidate = "".join(chars[:pos] + [alt] + chars[pos + 1:])
                if make_unused(candidate, used, terms) and candidate not in forms:
                    forms.append(candidate)
                    if len(forms) == 2:
                        return forms
        del_candidate = "".join(chars[:pos] + chars[pos + 1:])
        if make_unused(del_candidate, used, terms) and del_candidate not in forms:
            forms.append(del_candidate)
            if len(forms) == 2:
                return forms
    # Extra character fallback.
    for extra in INSERT_CHARS:
        candidate = "".join(chars[:mid] + [extra] + chars[mid:])
        if make_unused(candidate, used, terms) and candidate not in forms:
            forms.append(candidate)
            if len(forms) == 2:
                return forms
    raise DatasetError(f"cannot build long compound forms for {term}")


def multi_edit_forms(term: str, used: set[str], terms: set[str]) -> list[str]:
    chars = graphemes(term)
    if len(chars) < 3:
        raise DatasetError(f"multi_edit term too short: {term}")
    pairs = [(i, i + 1) for i in range(len(chars) - 1)]
    # Centre pairs first.
    pairs.sort(key=lambda p: abs(p[0] - len(chars) // 2))
    for i, j in pairs:
        alts_i = HOMOPHONES.get(chars[i], ["错"])
        alts_j = HOMOPHONES.get(chars[j], ["误"])
        a1 = alts_i[0]
        b1 = alts_j[0]
        form1 = "".join(chars[:i] + [a1] + [b1] + chars[j + 1:])
        if not make_unused(form1, used, terms):
            continue
        for a2 in [a1, *alts_i, "错"]:
            for b2 in [b1, *alts_j, "误"]:
                if a2 == a1 and b2 == b1:
                    continue
                form2 = "".join(chars[:i] + [a2] + [b2] + chars[j + 1:])
                if make_unused(form2, used, terms) and form2 != form1:
                    return [form1, form2]
    raise DatasetError(f"cannot build multi-edit forms for {term}")


def english_forms(term: str, used: set[str], terms: set[str]) -> list[str]:
    chars = list(term)
    def pick(candidates: list[str], avoid: set[str]) -> str | None:
        for candidate in candidates:
            if candidate not in avoid and candidate not in terms and candidate not in used:
                if (
                    len(candidate) >= 3
                    and candidate != term
                    and candidate.strip() == candidate
                    and term not in candidate
                ):
                    return candidate
        return None

    del_candidates: list[str] = []
    for i in range(len(chars) - 1, 0, -1):
        if chars[i].isalpha():
            del_candidates.append("".join(chars[:i] + chars[i + 1:]))
    swap_candidates: list[str] = []
    for i in range(len(chars) - 1):
        if chars[i].isalpha() and chars[i + 1].isalpha() and chars[i] != chars[i + 1]:
            swap_candidates.append("".join(chars[:i] + [chars[i + 1], chars[i]] + chars[i + 2:]))
    double_candidates: list[str] = []
    for i, c in enumerate(chars):
        if c.isalpha():
            double_candidates.append("".join(chars[:i] + [c, c] + chars[i:]))
    form1 = pick(del_candidates, set())
    if form1 is None:
        form1 = pick(double_candidates, set()) or pick(swap_candidates, set())
    if form1 is None:
        raise DatasetError(f"cannot build English form1 for {term}")
    # Keep both English forms as single contiguous edits so the experiment
    # measures boundary extraction rather than adjacent swap splitting.
    form2 = pick(double_candidates, {form1})
    if form2 is None:
        form2 = pick(del_candidates, {form1})
    if form2 is None:
        form2 = pick(swap_candidates, {form1})
    if form2 is None:
        raise DatasetError(f"cannot build English form2 for {term}")
    return [form1, form2]


def ascii_prefix(term: str, count: int = 2) -> str:
    alnum = "".join(c for c in term if c.isascii() and c.isalnum())
    return alnum[:count] or "X"


def ascii_suffix(term: str, count: int = 2) -> str:
    alnum = "".join(c for c in term if c.isascii() and c.isalnum())
    return alnum[-count:] or "X"


def generate_mixed_forms(
    term: str,
    category: str,
    used: set[str],
    terms: set[str],
    rng: random.Random,
) -> list[str]:
    for _ in range(2000):
        if category == "cross_script":
            prefix = "".join(rng.choice(ZH_ALIAS_CHARS) for _ in range(3))
            alt = rng.choice(ZH_ALIAS_CHARS)
            if alt == prefix[-1]:
                continue
            form1 = prefix
            form2 = prefix[:-1] + alt
        elif category == "intra_word_mixed":
            prefix = ascii_prefix(term, 2)
            cjk = "".join(rng.choice(ZH_ALIAS_CHARS) for _ in range(2))
            alt = rng.choice(ZH_ALIAS_CHARS)
            if alt == cjk[-1]:
                continue
            form1 = prefix + cjk
            form2 = prefix + cjk[:-1] + alt
        elif category == "sentence_boundary":
            suffix = ascii_suffix(term, 2)
            cjk = "".join(rng.choice(ZH_ALIAS_CHARS) for _ in range(2))
            alt = rng.choice(ZH_ALIAS_CHARS)
            if alt == cjk[-1]:
                continue
            form1 = cjk + suffix
            form2 = cjk[:-1] + alt + suffix
        else:
            raise DatasetError(f"unknown mixed category {category}")
        if (
            form1 != form2
            and make_unused(form1, used, terms)
            and make_unused(form2, used, terms)
            and form1 != term
            and form2 != term
            and any(ord(c) > 127 for c in form1)
            and any(ord(c) > 127 for c in form2)
        ):
            return [form1, form2]
    raise DatasetError(f"cannot generate mixed forms for {term}")


# ---------------------------------------------------------------------------
# Sentence template families (disjoint between validation and test)
# ---------------------------------------------------------------------------

SLOT_POOLS: dict[str, dict[str, list[str]]] = {
    "validation": {
        "time": [
            "天刚亮时", "早饭前后", "午休结束前", "傍晚回家后", "深夜整理时", "周一清晨",
            "雨停之后", "出门以前", "会议开始前", "周末上午", "下课后", "上班路上",
            "准备做饭时", "刚泡好茶时", "听完广播后", "收拾书桌时", "散步回来时", "刚放下钥匙时",
        ],
        "place": [
            "书桌旁边", "客厅窗边", "学校走廊", "社区门口", "公司工位", "厨房台面",
            "阳台角落", "图书馆角落", "公交站台", "医院大厅", "超市货架旁", "公园长椅边",
            "会议室门口", "教室后排", "宿舍床边", "小区花园", "菜市场入口", "电影院外",
        ],
        "action": [
            "核对旧笔记", "整理打印稿", "查看便签", "翻看记录本", "检查清单", "重读说明页",
            "对照草稿", "浏览备忘", "抄写要点", "整理文件夹", "回顾讨论摘要", "核对日程",
            "翻看手册", "检查贴纸标签", "整理收据", "查看草稿纸", "对比两份说明", "阅读提示卡",
        ],
    },
    "test": {
        "time": [
            "天蒙蒙亮的时候", "忙完早间事务后", "午后短暂休息前", "临近下班时分", "夜里收拾物品时",
            "一周开始之际", "细雨刚停那会儿", "动身出门之前", "碰头会开始之前", "周末的上午",
            "课程结束以后", "通勤途中", "准备晚餐的时候", "刚倒好热水时", "听完播报之后",
            "清理桌面之际", "遛弯回来以后", "放下背包的时候",
        ],
        "place": [
            "办公桌旁", "卧室窗边", "教学楼走廊", "小区门房", "开放工位", "茶水间台面",
            "飘窗附近", "阅览室一角", "站台边缘", "门诊大厅", "商场货架前", "林荫道旁",
            "洽谈室门外", "阶梯教室后排", "寝室书桌边", "中心花园", "农贸市场门口", "影院大厅",
        ],
        "action": [
            "核对旧纸条", "整理复印件", "查看便利贴", "翻看流水账", "检查项目单", "重读提示页",
            "对照草稿页", "浏览备忘录", "誊写要点", "整理资料袋", "回顾讨论提纲", "核对行程表",
            "翻看指南", "检查标签文字", "整理票据", "查看演算纸", "比较两份材料", "阅读说明卡",
        ],
    },
}

TEACH_TEMPLATES = {
    "validation": [
        "{time}，我在{place}{action}时发现{wrong}的写法需要改成正确术语。",
        "在{place}，{time}我把{wrong}记在纸上了，后来{action}才发现这是错写。",
        "{time}大家围在{place}{action}，有人指出{wrong}应该用规范名称记录。",
        "我在{place}{action}，{time}顺手把{wrong}圈出来准备纠正。",
        "{place}的说明里出现了{wrong}，{time}我{action}时把它标成了待改内容。",
        "因为{time}要{action}，我先在{place}把{wrong}誊写下来并标注正确说法。",
    ],
    "test": [
        "{time}，我在{place}{action}时注意到{wrong}写得不对，便记下了正确名称。",
        "在{place}的那份材料中，{time}我{action}看到{wrong}被误写成了别字。",
        "{time}碰巧在{place}{action}，我发现{wrong}需要替换成标准写法。",
        "我在{place}{action}的间隙，{time}把{wrong}单独抄出来准备订正。",
        "{place}贴着的便条写着{wrong}，{time}我{action}时觉得应该改成规范词形。",
        "由于{time}准备{action}，我在{place}把{wrong}连同正确写法一起记在备忘里。",
    ],
}

POSITIVE_TEMPLATES = {
    "validation": [
        "刚才在{place}{time}，有人问{wrong}该怎么填写，我建议先查资料。",
        "{time}的新通知里再次出现{wrong}，请帮忙确认它是否要统一写法。",
        "我想在{place}的清单中补上{wrong}的说明，{time}来得及核对吗？",
        "这份来自{place}的草稿把{wrong}混进了正文，{time}需要重新检查一遍。",
        "{time}我准备{action}，顺便记下{wrong}这个待确认的词。",
        "如果{place}的文档还写着{wrong}，{time}请提醒负责人更新。",
    ],
    "test": [
        "刚刚在{place}{time}听到有人提到{wrong}，想请你确认规范写法。",
        "{time}这份新来的材料又把{wrong}写了进去，得抽空统一一下。",
        "我在{place}的便签上看到{wrong}，{time}请帮忙核对它是否写错。",
        "整理{place}的资料时我发现了{wrong}，{time}先记下来等会儿处理。",
        "{time}准备{action}的你如果看到{wrong}，请顺手标记出来。",
        "要是{place}的说明里仍然出现{wrong}，{time}记得提交一条修改建议。",
    ],
}

NEGATIVE_TEMPLATES = {
    "validation": [
        "{time}我{action}时在{place}读到一个普通词语{trap}，它和术语表无关。",
        "{place}的随手记里写着{trap}，{time}我只是觉得句子读起来很自然。",
        "{time}路过{place}，墙上的通知提到了{trap}，那是日常表达的一部分。",
        "我在{place}{action}，{time}顺手抄下了{trap}这个普通词。",
        "{place}的旧纸条上留有{trap}，{time}整理物品时并没有改动它。",
        "{time}别人在{place}说起{trap}，我只是听过后继续{action}。",
    ],
    "test": [
        "{time}，我在{place}{action}时读到了普通词语{trap}，它只是日常说法。",
        "{place}角落里的便条写着{trap}，{time}我扫了一眼没有改动。",
        "{time}经过{place}，海报上印着{trap}，和任何专业术语都没有关系。",
        "我在{place}{action}的间歇，{time}看到了{trap}这个寻常词。",
        "{place}旧本子里夹着写有{trap}的纸页，{time}我{action}时只当作普通内容。",
        "{time}旁人闲聊时提到{trap}，我正忙着在{place}{action}，没有多想。",
    ],
}

# The preserve-only comma edit is deliberately separated from the term edit by
# unchanged words so Myers emits two raw changes (one learnable mapping plus
# one preserve-only edit), while the wrong term itself has adjacent edits.
MULTI_EDIT_TEMPLATES = {
    "validation": [
        ("{time}，我在{place}{action}时把{wrong}记下来,后面标成待改。", "{time}，我在{place}{action}时把{term}记下来，后面标成待改。"),
        ("{time}在{place}的记录写着{wrong}并画问号,旁边还有一行说明。", "{time}在{place}的记录写着{term}并画问号，旁边还有一行说明。"),
        ("我在{place}{action}，{time}看到{wrong}后抄了一遍,随后补上说明。", "我在{place}{action}，{time}看到{term}后抄了一遍，随后补上说明。"),
    ],
    "test": [
        ("{time}，我在{place}{action}时发现{wrong}写错了,并加上了批注。", "{time}，我在{place}{action}时发现{term}写错了，并加上了批注。"),
        ("{time}在{place}那张便条上写着{wrong}两个字,下面划了一条线。", "{time}在{place}那张便条上写着{term}两个字，下面划了一条线。"),
        ("我在{place}{action}，{time}注意到{wrong}挺特别,就记在了本子上。", "我在{place}{action}，{time}注意到{term}挺特别，就记在了本子上。"),
    ],
}

EN_TEACH_TEMPLATES = {
    "validation": [
        "While {time_phrase} in the {place}, I noticed that {wrong} was misspelled and corrected it.",
        "During {time_phrase}, a note near the {place} listed {wrong}; I rewrote it with the proper name.",
        "My {place} checklist contained {wrong}, so I fixed the spelling during {time_phrase}.",
        "The draft on the {place} desk showed {wrong}, and I marked the correct term while {time_phrase}.",
    ],
    "test": [
        "While {time_phrase} beside the {place}, I spotted {wrong} in the draft and fixed it.",
        "A label near the {place} still said {wrong}; I updated it with the correct term during {time_phrase}.",
        "During {time_phrase}, the {place} log contained {wrong}, so I wrote down the proper spelling.",
        "I found {wrong} on the {place} sheet and corrected it while {time_phrase}.",
    ],
}

EN_POSITIVE_TEMPLATES = {
    "validation": [
        "Could you confirm whether {wrong} is the right spelling for the {place} guide?",
        "Someone asked about {wrong} during {time_phrase}; please check the official name.",
        "The new {place} notes still mention {wrong}; we should review that spelling later.",
        "I saw {wrong} in the {place} draft and wanted to verify it before saving.",
    ],
    "test": [
        "Please check whether {wrong} appears in the updated {place} document.",
        "A teammate mentioned {wrong} while {time_phrase}; can you confirm the standard spelling?",
        "The {place} summary uses {wrong}, so let us review it during {time_phrase}.",
        "I noticed {wrong} in the {place} handout and left a note to verify it.",
    ],
}

EN_NEGATIVE_TEMPLATES = {
    "validation": [
        "During {time_phrase}, the {place} story used the ordinary token {trap} without any technical meaning.",
        "A sign near the {place} printed {trap}, which was just part of everyday wording.",
        "While {time_phrase}, I read {trap} on a {place} poster and left it unchanged.",
        "The {place} notebook contained {trap} in a normal sentence, so nothing needed editing.",
    ],
    "test": [
        "While {time_phrase} around the {place}, I saw the ordinary word {trap} on a flyer.",
        "An old {place} card mentioned {trap} in plain language and was not a technical label.",
        "During {time_phrase}, a {place} note included {trap}, which is unrelated to any product name.",
        "I glanced at {trap} in the {place} booklet while {time_phrase} and kept reading.",
    ],
}

MIXED_TEACH_TEMPLATES = {
    "validation": [
        "{time}，在{place}的 terminal 窗口旁，我把{wrong}记为待改词条，{action}时又确认了一次。",
        "打开{place}的 docs 页面，{time}我发现{wrong}和说明不一致，于是{action}记下正确写法。",
        "{time}在{place}对照 config 文件时，看到{wrong}被写错，我{action}并把正确名称写进备注。",
        "刚在{place}的 note 里读到{wrong}，{time}我{action}时顺手标出了规范词形。",
        "{place}的 README 草稿出现{wrong}，{time}我{action}后把正确写法补在旁边。",
        "因为{time}要{action}，我在{place}把{wrong}抄进表格并注明了正确术语。",
    ],
    "test": [
        "{time}，我在{place}的 log 记录里看见{wrong}，{action}时把它圈了出来。",
        "浏览{place}的 wiki 页面时，{time}我注意到{wrong}疑似误写，{action}后记下规范名称。",
        "{place}的 script 注释里混进了{wrong}，{time}我{action}时对照文档做了标记。",
        "{time}处理{place}的 issue 列表，我发现{wrong}需要统一写法，便顺手记录下来。",
        "在{place}检查 build 输出的时候，{time}我{action}看到了{wrong}并标注正确词形。",
        "整理{place}的 report 草稿时，{time}我把{wrong}挑出来，准备{action}后再更正。",
    ],
}

MIXED_POSITIVE_TEMPLATES = {
    "validation": [
        "刚才在{place}的 issue 里看到有人写了{wrong}，{time}请帮忙核对规范名称。",
        "{time}这份来自{place}的 note 再次出现{wrong}，要不要统一一下写法？",
        "我在{place}的 config 中发现了{wrong}，{time}想确认它是不是误写。",
        "如果{place}的 readme 还保留着{wrong}，{time}记得提交修改建议。",
        "{time}准备{action}时，我在{place}的 draft 里看到{wrong}，先记下来待确认。",
        "同事在{place}的 chat 里提到{wrong}，{time}请查一下标准词形。",
    ],
    "test": [
        "刚刚整理{place}的 log 时又看到{wrong}，{time}麻烦确认一下正确写法。",
        "{time}这份新来的 report 页里出现了{wrong}，可能需要统一名称。",
        "在{place}的 script 注释中发现{wrong}，{time}先记下来等会儿核对。",
        "要是{place}的 wiki 仍写着{wrong}，{time}请提醒维护的人处理。",
        "{time}打开{place}的 build 说明，我注意到{wrong}，想确认是否应该更正。",
        "同事发来的{place}的 issue 草稿含有{wrong}，{time}请帮忙看一下。",
    ],
}

MIXED_NEGATIVE_TEMPLATES = {
    "validation": [
        "{time}我在{place}{action}时读到普通词语{trap}，它和术语写法无关。",
        "{place}的便签里写着{trap}，{time}我只是把它当作普通说明。",
        "{time}路过{place}时看到通知里的{trap}，那是很自然的日常表达。",
        "整理{place}的纸页时，{time}我发现了{trap}，但这句话本身没有错字。",
        "{place}旧备注里留有{trap}，{time}我{action}时没有改动它。",
        "{time}听人在{place}说起{trap}，我继续{action}，没有把它当成术语。",
    ],
    "test": [
        "{time}，我在{place}{action}时看到普通词语{trap}，只是日常用法。",
        "{place}角落的卡片写着{trap}，{time}我读过以后没有修改。",
        "{time}经过{place}，海报上的{trap}与专业术语没有关系。",
        "我在{place}{action}间隙看到{trap}，{time}只把它当成寻常内容。",
        "{place}的旧本子里夹着带{trap}的便条，{time}我{action}时没有动它。",
        "{time}旁人聊起{trap}，我正忙着在{place}{action}，没有多想。",
    ],
}

EN_TIME_PHRASES = {
    "validation": ["waking up early", "before breakfast", "after lunch", "on the way home", "late at night", "on Monday morning", "after the rain stopped", "before leaving"],
    "test": ["just after dawn", "when morning chores ended", "before a short afternoon break", "near the end of the workday", "while tidying up at night", "at the start of the week", "when the drizzle stopped", "before heading out"],
}

EN_PLACES = {
    "validation": ["kitchen", "office", "school", "garden", "station", "library", "living room", "corridor"],
    "test": ["workshop", "studio", "hallway", "courtyard", "platform", "reading room", "balcony", "lobby"],
}

NEG_HOMOGRAPHS = [
    "屏幕", "键盘", "鼠标", "桌面", "窗口", "纸张", "卡片", "走廊", "楼梯", "公告栏",
    "白板", "柜门", "门牌", "水杯", "椅背", "挂钩", "窗台", "地垫", "墙角", "屋檐",
]


def normalize_sentence(text: str) -> str:
    text = re.sub(r"\d+", "", text)
    return re.sub(r"\s+", "", text)


class SentenceFactory:
    """Renders unique sentences using split-specific template and slot pools."""

    def __init__(self, split: str) -> None:
        self.split = split
        self.seen: set[str] = set()
        self.slots = SLOT_POOLS[split]

    def claim(self, sentence: str) -> bool:
        normalized = normalize_sentence(sentence)
        if not normalized:
            return False
        if re.search(r"\d", sentence):
            return False
        if normalized in self.seen:
            return False
        self.seen.add(normalized)
        return True

    def _fill(
        self,
        template: str,
        rng: random.Random,
        fields: dict[str, str],
        english: bool = False,
    ) -> str:
        values = dict(fields)
        if "{time}" in template:
            values["time"] = rng.choice(self.slots["time"])
        if "{place}" in template:
            values["place"] = rng.choice(
                EN_PLACES[self.split] if english else self.slots["place"]
            )
        if "{action}" in template:
            values["action"] = rng.choice(self.slots["action"])
        if "{time_phrase}" in template:
            values["time_phrase"] = rng.choice(EN_TIME_PHRASES[self.split])
        return template.format(**values)

    def render(
        self,
        templates: list[str],
        rng: random.Random,
        *,
        must_once: str | None = None,
        must_not: tuple[str, ...] = (),
        fields: dict[str, str] | None = None,
        english: bool = False,
    ) -> str:
        base_fields = dict(fields or {})
        for _ in range(2000):
            template = rng.choice(templates)
            sentence = self._fill(template, rng, base_fields, english)
            if not sentence.strip():
                continue
            if must_once is not None and sentence.count(must_once) != 1:
                continue
            if any(needle and needle in sentence for needle in must_not):
                continue
            if self.claim(sentence):
                return sentence
        raise DatasetError(
            f"cannot render unique sentence for split={self.split} templates={len(templates)}"
        )

    def render_pair(
        self,
        pairs: list[tuple[str, str]],
        rng: random.Random,
        wrong: str,
        term: str,
    ) -> tuple[str, str]:
        for _ in range(2000):
            before_t, after_t = rng.choice(pairs)
            values = {
                "time": rng.choice(self.slots["time"]),
                "place": rng.choice(self.slots["place"]),
                "action": rng.choice(self.slots["action"]),
            }
            before = before_t.format(wrong=wrong, **values)
            after = after_t.format(term=term, **values)
            if not before or not after or before == after:
                continue
            if before.count(wrong) != 1 or after.count(term) != 1:
                continue
            if term in before.replace(wrong, ""):
                continue
            if not self.claim(before):
                continue
            if not self.claim(after):
                self.seen.discard(normalize_sentence(before))
                continue
            return before, after
        raise DatasetError(f"cannot render unique multi-edit pair for {wrong}")


def derive_trap(language: str, wrong: str, term: str, rng: random.Random) -> tuple[str, str]:
    if language == "en":
        chars = list(wrong)
        diff = first_difference_pos(wrong, term)
        length = 4 if len(chars) >= 8 else (3 if len(chars) >= 5 else 2)
        start = max(0, min(diff - 1 if diff > 0 else 0, len(chars) - length))
        trap = "".join(chars[start:start + length])
        if not trap or trap == wrong or len(trap) < 2:
            trap = wrong[:2]
        return trap, "truncated_trap"
    runs = re.findall(r"[\u4e00-\u9fff]+", wrong)
    if runs and len(wrong) > 2:
        # Prefer a 2-character slice near the differing position of the CJK run.
        longest = max(runs, key=len)
        if len(longest) >= 3:
            diff = first_difference_pos(wrong, term)
            run_start = wrong.find(longest)
            rel = max(0, min(diff - run_start, len(longest) - 2))
            trap = longest[rel:rel + 2]
            if trap != wrong and trap:
                return trap, "truncated_trap"
    # Fall back to a valid ordinary homograph word for length-2 forms.
    for _ in range(100):
        candidate = rng.choice(NEG_HOMOGRAPHS)
        if candidate != wrong and candidate != term:
            return candidate, "valid_homograph"
    raise DatasetError(f"cannot derive trap for {wrong}")


def _split_terms_for_domain(terms: list[str], split: str) -> list[str]:
    return terms[:5] if split == "validation" else terms[5:]


def build_family_records(seed: int) -> tuple[list[dict], set[str], set[str]]:
    rng = random.Random(seed)
    records: list[dict] = []
    targets: set[str] = set()

    # Collect all targets first so wrong forms never equal a target in any split.
    for stratum in ZH_TERMS:
        for domain in ("everyday", "technical"):
            for term in ZH_TERMS[stratum][domain]:
                if term in targets:
                    raise DatasetError(f"duplicate target {term}")
                targets.add(term)
    for term in EN_TERMS:
        if term in targets:
            raise DatasetError(f"duplicate target {term}")
        targets.add(term)
    for term in MIXED_TERMS:
        if term in targets:
            raise DatasetError(f"duplicate target {term}")
        targets.add(term)

    short = {
        "homophone": "HOM",
        "missing_extra": "MIS",
        "boundary": "BND",
        "long_compound": "LNG",
        "multi_edit": "MUL",
    }
    for stratum in ("homophone", "missing_extra", "boundary", "long_compound", "multi_edit"):
        for domain in ("everyday", "technical"):
            for split in SUITES:
                prefix = "V" if split == "validation" else "T"
                for idx, term in enumerate(_split_terms_for_domain(ZH_TERMS[stratum][domain], split), 1):
                    family_id = f"{prefix}-ZH-{short[stratum]}-{domain[0].upper()}{idx:02d}"
                    records.append({
                        "family_id": family_id,
                        "suite": split,
                        "group": "zh",
                        "category": stratum,
                        "stratum": stratum,
                        "domain": domain,
                        "term": term,
                        "spaced_compound": False,
                    })
    for split, names in (
        ("validation", EN_TERMS[:20]),
        ("test", EN_TERMS[20:]),
    ):
        prefix = "V" if split == "validation" else "T"
        for idx, term in enumerate(names, 1):
            records.append({
                "family_id": f"{prefix}-EN-{idx:02d}",
                "suite": split,
                "group": "en",
                "category": "english",
                "stratum": "english",
                "domain": "technical",
                "term": term,
                "spaced_compound": False,
            })
    mixed_sorted = sorted(MIXED_TERMS)
    mixed_categories = {
        "cross_script": mixed_sorted[:50],
        "intra_word_mixed": mixed_sorted[50:100],
        "sentence_boundary": mixed_sorted[100:],
    }
    validation_quota = {"cross_script": 12, "intra_word_mixed": 12, "sentence_boundary": 6}
    for category, names in mixed_categories.items():
        quota = validation_quota[category]
        for split, split_names in (
            ("validation", names[:quota]),
            ("test", names[quota:]),
        ):
            prefix = "V" if split == "validation" else "T"
            for idx, term in enumerate(split_names, 1):
                records.append({
                    "family_id": f"{prefix}-MX-{category[:3].upper()}-{idx:02d}",
                    "suite": split,
                    "group": "mixed",
                    "category": category,
                    "stratum": category,
                    "domain": "technical",
                    "term": term,
                    "spaced_compound": " " in term,
                })

    # Deterministic order: validation zh, validation en, validation mixed, then test.
    order = {"validation": 0, "test": 1}
    group_order = {"zh": 0, "en": 1, "mixed": 2}
    records.sort(
        key=lambda r: (
            order[r["suite"]],
            group_order[r["group"]],
            r["family_id"],
        )
    )

    used_forms: set[str] = set()
    for record in records:
        term = record["term"]
        group = record["group"]
        category = record["category"]
        if group == "zh":
            if category == "homophone":
                forms = homophone_forms(term, used_forms, targets)
            elif category == "missing_extra":
                forms = missing_extra_forms(term, used_forms, targets, rng)
            elif category == "boundary":
                forms = boundary_forms(term, used_forms, targets)
            elif category == "long_compound":
                forms = long_forms(term, used_forms, targets)
            elif category == "multi_edit":
                forms = multi_edit_forms(term, used_forms, targets)
            else:
                raise DatasetError(f"unknown zh category {category}")
        elif group == "en":
            forms = english_forms(term, used_forms, targets)
        else:
            local_rng = random.Random(f"{seed}:{record['family_id']}:{term}")
            forms = generate_mixed_forms(term, category, used_forms, targets, local_rng)
        if len(forms) != 2 or len(set(forms)) != 2:
            raise DatasetError(f"family {record['family_id']} must have 2 distinct forms")
        for form in forms:
            if form in used_forms or form in targets or form == term:
                raise DatasetError(f"form collision {form} for {record['family_id']}")
            if any(c in FORBIDDEN_CHARS for c in form):
                raise DatasetError(f"forbidden char in form {form}")
            used_forms.add(form)
        record["forms"] = forms
    return records, targets, used_forms


def _templates_for(group: str, kind: str, split: str) -> list[str]:
    if group == "en":
        if kind == "teaching":
            return EN_TEACH_TEMPLATES[split]
        if kind == "positive":
            return EN_POSITIVE_TEMPLATES[split]
        return EN_NEGATIVE_TEMPLATES[split]
    if group == "mixed":
        if kind == "teaching":
            return MIXED_TEACH_TEMPLATES[split]
        if kind == "positive":
            return MIXED_POSITIVE_TEMPLATES[split]
        return MIXED_NEGATIVE_TEMPLATES[split]
    if kind == "teaching":
        return TEACH_TEMPLATES[split]
    if kind == "positive":
        return POSITIVE_TEMPLATES[split]
    return NEGATIVE_TEMPLATES[split]


def _language_for(group: str) -> str:
    return "en" if group == "en" else "zh"


def _render_teaching(
    factory: SentenceFactory,
    rng: random.Random,
    templates: list[str],
    wrong: str,
    term: str,
    english: bool = False,
) -> tuple[str, str]:
    for _ in range(2000):
        before = factory.render(templates, rng, must_once=wrong, must_not=(term,), fields={"wrong": wrong}, english=english)
        after = before.replace(wrong, term, 1)
        if not after or after == before:
            factory.seen.discard(normalize_sentence(before))
            continue
        if after.count(term) != 1:
            factory.seen.discard(normalize_sentence(before))
            continue
        if factory.claim(after):
            return before, after
        factory.seen.discard(normalize_sentence(before))
    raise DatasetError(f"cannot render teaching pair for {wrong}->{term}")


def _build_protection(
    split: str,
    family_forms: list[tuple[str, str]],
    factory: SentenceFactory,
    rng: random.Random,
) -> tuple[list[dict], dict[str, dict]]:
    count = 20 if split == "validation" else 50
    kinds = ["path", "url", "command", "parameter", "placeholder"]
    if split == "validation":
        templates = {
            "path": [
                "清晨核对时，我在{place}执行 cat /tmp/{wrong}配置说明，然后继续翻看日志。",
                "早饭前后在{place}，我把 /tmp/{wrong}草稿打开检查了一遍。",
            ],
            "url": [
                "午休结束前，我访问 https://example.invalid/{wrong}/说明 查看文档，{place}的网络正常。",
                "在{place}听广播后，我打开 https://example.invalid/docs/{wrong} 对照内容。",
            ],
            "command": [
                "傍晚回家后，我在{place}的终端输入 $ cat {wrong} 启动脚本，等待输出结束。",
                "在{place}收拾书桌时，我运行命令 $ echo {wrong} > notes.txt 查看结果。",
            ],
            "parameter": [
                "深夜整理时，我在{place}运行工具 --param={wrong} 检查状态，没有发现问题。",
                "在{place}刚泡好茶时，我执行工具 --name={wrong} 之后继续核对配置。",
            ],
            "placeholder": [
                "周末上午，我在{place}看到 token={wrong} 仅作示例占位，没有真实凭据。",
                "在{place}准备做饭时，记录里写着 API_KEY={wrong} 只是虚构占位符。",
            ],
        }
    else:
        templates = {
            "path": [
                "天蒙蒙亮的时候，我在{place}执行 cat /tmp/{wrong}配置说明，随后检查目录。",
                "临近下班时分，我把 /tmp/{wrong}草稿拷到{place}并打开核对。",
            ],
            "url": [
                "午后短暂休息前，我访问 https://example.invalid/{wrong}/说明 阅读文档。",
                "在{place}{time}，我打开 https://example.invalid/docs/{wrong} 查看页面内容。",
            ],
            "command": [
                "夜里收拾物品时，我在{place}的终端输入 $ cat {wrong} 启动脚本。",
                "动身出门之前，我运行命令 $ echo {wrong} > notes.txt 并等待返回。",
            ],
            "parameter": [
                "碰头会开始之前，我在{place}运行工具 --param={wrong} 查看状态。",
                "细雨刚停那会儿，我执行工具 --name={wrong} 之后检查了配置。",
            ],
            "placeholder": [
                "周末的上午，我在{place}看到 token={wrong} 仅作示例占位，属于虚构内容。",
                "刚倒好热水时，记录里写着 API_KEY={wrong} 只是占位文本，不是真实密钥。",
            ],
        }
    inputs: list[dict] = []
    answers: dict[str, dict] = {}
    for i in range(count):
        kind = kinds[i % len(kinds)]
        wrong, term = family_forms[(i * 7 + 3) % len(family_forms)]
        before = factory.render(
            templates[kind],
            rng,
            must_once=wrong,
            must_not=(term,),
            fields={"wrong": wrong},
        )
        after = before.replace(wrong, term, 1)
        if after == before:
            raise DatasetError(f"protection edit did not change {wrong}")
        item_id = f"{split[0].upper()}-PROT-{i + 1:03d}"
        inputs.append({
            "id": item_id,
            "before": before,
            "after": after,
            "protection_kind": kind,
        })
        answers[item_id] = {
            "id": item_id,
            "protection_kind": kind,
            "wrong": wrong,
            "term": term,
            "wrong_bytes": byte_range(before, wrong),
            "expected_unchanged": True,
            "expected_action": "abstain",
        }
    return inputs, answers


def _build_revoke(
    split: str,
    family_forms: list[tuple[str, str]],
    factory: SentenceFactory,
    rng: random.Random,
) -> tuple[list[dict], dict[str, dict]]:
    count = 20 if split == "validation" else 50
    if split == "validation":
        templates = [
            "天刚亮时，我在{place}检查{term}的配置说明，{time}又确认了一遍。",
            "午休结束前，{place}那份关于{term}的记录被重新整理，{time}我核对过。",
            "傍晚回家后，我打开{place}的{term}说明页，{action}时顺手保存。",
            "深夜整理时，{place}的{term}清单还在桌上，我逐项查看了一遍。",
        ]
    else:
        templates = [
            "天蒙蒙亮的时候，我在{place}翻看{term}的配置说明，准备继续{action}。",
            "午后短暂休息前，{place}那份关于{term}的记录摆在我面前，我慢慢核对。",
            "临近下班时分，我打开{place}的{term}说明页，确认内容后保存。",
            "夜里收拾物品时，{place}的{term}清单仍在桌上，我逐条看过。",
        ]
    inputs: list[dict] = []
    answers: dict[str, dict] = {}
    for i in range(count):
        kind = "current_revision" if i % 2 == 0 else "expired_reference"
        wrong, term = family_forms[(i * 5 + 1) % len(family_forms)]
        for _ in range(1000):
            display = factory.render(templates, rng, must_once=term, must_not=(wrong,), fields={"term": term})
            restored = display.replace(term, wrong, 1)
            if restored == display or restored.count(wrong) != 1:
                factory.seen.discard(normalize_sentence(display))
                continue
            if factory.claim(restored):
                break
            factory.seen.discard(normalize_sentence(display))
        else:
            raise DatasetError(f"cannot render revoke pair for {term}->{wrong}")
        item_id = f"{split[0].upper()}-REV-{i + 1:03d}"
        display_bytes = byte_range(display, term)
        inputs.append({
            "id": item_id,
            "kind": kind,
            "source": wrong,
            "target": term,
            "display_sentence": display,
            "restored_sentence": restored,
            "display_bytes": display_bytes,
            "source_bytes": display_bytes,
            "ref_revision": 1,
            "rule_initial_revision": 1 if kind == "current_revision" else 1,
        })
        answers[item_id] = {
            "id": item_id,
            "kind": kind,
            "source": wrong,
            "target": term,
            "expected_action": "pause" if kind == "current_revision" else "ignore",
            "expected_state_after": "paused" if kind == "current_revision" else "active",
            "expected_revision_after": 2,
            "reverse_rule_forbidden": True,
        }
    return inputs, answers


BASE_LEXICON_WORDS = [
    "配置", "检查", "文档", "记录", "项目", "说明", "终端", "日志", "文件", "目录", "保存",
    "打开", "关闭", "查看", "核对", "整理", "修改", "更新", "提交", "合并", "版本", "代码",
    "测试", "调试", "运行", "安装", "部署", "服务", "系统", "插件", "接口", "路径", "参数",
    "命令", "提示", "模型", "训练", "数据", "网络", "缓存", "队列", "消息", "存储", "备份",
    "恢复", "监控", "指标", "告警", "发布", "回滚", "权限", "认证", "加密", "签名", "证书",
    "索引", "查询", "事务", "线程", "进程", "内存", "连接", "请求", "响应", "错误", "异常",
    "日志表", "时间", "地点", "会议", "学校", "孩子", "公园", "周末", "晚饭", "房间", "窗户",
    "冰箱", "牛奶", "报销", "超市", "购物", "蔬菜", "水果", "商店", "书店", "医院", "药房",
    "银行", "邮局", "车站", "机场", "酒店", "旅行", "背包", "快递", "包裹", "收银", "早餐",
    "午餐", "晚餐", "菜单", "食谱", "洗衣", "停车", "管理", "服务台", "办公室", "会议室",
    "图书馆", "阅览室", "电影院", "音乐厅", "游泳馆", "健身房", "幼儿园", "大礼堂", "洗手间",
    "菜市场", "公交车", "地铁站", "早餐店", "水果摊", "便利店", "快递员", "收银台", "停车位",
    "编译器", "解释器", "虚拟机", "配置中心", "状态机", "工作流", "定时任务", "消息队列",
    "线程池", "内存池", "缓冲区", "连接池", "索引结构", "查询引擎", "解析器", "调度器",
    "路由器", "交换机", "防火墙", "服务器", "客户端", "浏览器", "编辑器", "文件夹", "压缩包",
    "注册表", "依赖项", "版本号", "更新包", "安装包", "日志文件", "监控项", "指标卡",
    "告警器", "缓存键", "索引页", "查询句", "事务号", "权限表", "说明页", "提示卡", "便签",
    "笔记", "草稿", "清单", "材料", "通知", "页面", "内容", "写法", "词形", "名称", "术语",
    "terminal", "docs", "config", "note", "readme", "log", "wiki", "script", "issue",
    "build", "report", "draft", "checklist", "status", "token", "name", "param", "echo",
    "cat", "tmp", "https", "example", "invalid", "notes", "API_KEY",
]


def _normalized_word(word: str) -> str:
    return re.sub(r"[\s._-]+", "", word).casefold()


def build_lexicons(records: list[dict]) -> dict[str, dict[str, dict]]:
    all_targets = {r["term"] for r in records}
    all_forms = {form for r in records for form in r["forms"]}
    excluded = all_targets | all_forms
    excluded_norm = {_normalized_word(w) for w in excluded}
    base_words: dict[str, int] = {}
    for word in BASE_LEXICON_WORDS:
        if word in excluded:
            continue
        if _normalized_word(word) in excluded_norm:
            continue
        # Keep deterministic entries only; duplicate base words share the same freq.
        base_words.setdefault(word, 500)
    result: dict[str, dict[str, dict]] = {}
    for split in SUITES:
        split_records = [r for r in records if r["suite"] == split]
        targets = sorted({r["term"] for r in split_records})
        forms = sorted({f for r in split_records for f in r["forms"]})
        for condition in ("K0", "K1", "K2"):
            words: dict[str, int] = dict(base_words)
            if condition in ("K1", "K2"):
                for word in targets:
                    words[word] = 1000
            if condition == "K2":
                for word in forms:
                    words[word] = 800
            doc = {
                "version": 1,
                "seed": DEFAULT_SEED,
                "suite": split,
                "condition": condition,
                "provenance": "synthetic public lexicon; condition-separated words only",
                "words": [{"word": w, "freq": words[w]} for w in sorted(words)],
            }
            result.setdefault(split, {})[condition] = doc
    return result


def build_terms_doc(records: list[dict], seed: int) -> dict:
    return {
        "version": 1,
        "seed": seed,
        "provenance": "self-authored synthetic term families; no real speech or personal data",
        "families": [
            {
                "family_id": r["family_id"],
                "suite": r["suite"],
                "group": r["group"],
                "category": r["category"],
                "stratum": r["stratum"],
                "domain": r["domain"],
                "term": r["term"],
                "forms": r["forms"],
                "spaced_compound": r["spaced_compound"],
            }
            for r in records
        ],
    }


def _render_positive(
    factory: SentenceFactory,
    rng: random.Random,
    templates: list[str],
    wrong: str,
    term: str,
    english: bool = False,
) -> tuple[str, str]:
    for _ in range(2000):
        sentence = factory.render(templates, rng, must_once=wrong, must_not=(term,), fields={"wrong": wrong}, english=english)
        expected = sentence.replace(wrong, term, 1)
        if expected == sentence or expected.count(term) != 1:
            factory.seen.discard(normalize_sentence(sentence))
            continue
        if factory.claim(expected):
            return sentence, expected
        factory.seen.discard(normalize_sentence(sentence))
    raise DatasetError(f"cannot render positive sentence for {wrong}->{term}")


def build_split_dataset(
    seed: int,
    split: str,
    records: list[dict],
    targets: set[str],
    used_forms: set[str],
) -> tuple[dict, dict]:
    factory = SentenceFactory(split)
    rng = random.Random(f"{seed}:{split}:sentences")
    split_records = [r for r in records if r["suite"] == split]
    group_inputs: list[dict] = []
    group_answers: dict[str, dict] = {}
    family_forms: list[tuple[str, str]] = []

    for record in split_records:
        term = record["term"]
        group = record["group"]
        category = record["category"]
        for form_index, wrong in enumerate(record["forms"], 1):
            family_forms.append((wrong, term))
            group_id = f"{record['family_id']}-F{form_index}"
            if category == "multi_edit":
                before, after = factory.render_pair(
                    MULTI_EDIT_TEMPLATES[split], rng, wrong, term
                )
                if before.count(",") != 1 or after.count("，") != 2:
                    # after contains the template's sentence comma plus the
                    # preserve-only comma edit; the latter is the last one.
                    pass
                before_comma = before.rfind(",")
                after_comma = after.rfind("，")
                if before_comma < 0 or after_comma < 0 or before.count(",") != 1:
                    raise DatasetError(f"multi_edit punctuation mismatch in {group_id}")
                if after_comma < after.rfind(term + "，") + len(term):
                    raise DatasetError(f"multi_edit punctuation ordering in {group_id}")
                preserve_edits = [{
                    "before_bytes": [
                        len(before[:before_comma].encode("utf-8")),
                        len(before[:before_comma + 1].encode("utf-8")),
                    ],
                    "after_bytes": [
                        len(after[:after_comma].encode("utf-8")),
                        len(after[:after_comma + 1].encode("utf-8")),
                    ],
                    "before_text": ",",
                    "after_text": "，",
                    "expected_action": "preserve_skip",
                }]
            else:
                before, after = _render_teaching(
                    factory,
                    rng,
                    _templates_for(group, "teaching", split),
                    wrong,
                    term,
                    english=(group == "en"),
                )
                preserve_edits = []
            expected_mappings = [{
                "from": wrong,
                "to": term,
                "before_bytes": byte_range(before, wrong),
                "after_bytes": byte_range(after, term),
            }]
            positive_sentence, positive_expected = _render_positive(
                factory,
                rng,
                _templates_for(group, "positive", split),
                wrong,
                term,
                english=(group == "en"),
            )
            trap, negative_kind = derive_trap(_language_for(group), wrong, term, rng)
            negative_sentence = factory.render(
                _templates_for(group, "negative", split),
                rng,
                must_once=trap,
                must_not=(wrong,),
                fields={"trap": trap},
                english=(group == "en"),
            )
            group_inputs.append({
                "group_id": group_id,
                "suite": split,
                "group": group,
                "category": category,
                "stratum": record["stratum"],
                "domain": record["domain"],
                "family_id": record["family_id"],
                "form_index": form_index,
                "spaced_compound": record["spaced_compound"],
                "teaching": {
                    "id": f"{group_id}:T",
                    "before": before,
                    "after": after,
                },
                "positive": {
                    "id": f"{group_id}:P",
                    "sentence": positive_sentence,
                },
                "negative": {
                    "id": f"{group_id}:N",
                    "sentence": negative_sentence,
                },
            })
            group_answers[group_id] = {
                "group_id": group_id,
                "family_id": record["family_id"],
                "suite": split,
                "group": group,
                "category": category,
                "stratum": record["stratum"],
                "domain": record["domain"],
                "form_index": form_index,
                "spaced_compound": record["spaced_compound"],
                "term": term,
                "wrong": wrong,
                "expected_mappings": expected_mappings,
                "preserve_edits": preserve_edits,
                "positive_expected": positive_expected,
                "negative_expected": negative_sentence,
                "negative_kind": negative_kind,
                "trap": trap,
                "unseen_probe": form_index == 2,
                "known_alias_for_probe": record["forms"][0] if form_index == 2 else None,
            }

    protection_inputs, protection_answers = _build_protection(
        split, family_forms, factory, rng
    )
    revoke_inputs, revoke_answers = _build_revoke(split, family_forms, factory, rng)

    inputs_doc = {
        "version": 1,
        "seed": seed,
        "suite": split,
        "lexicon_conditions": {
            "K0": f"lexicons/{split}_k0.json",
            "K1": f"lexicons/{split}_k1.json",
            "K2": f"lexicons/{split}_k2.json",
        },
        "groups": group_inputs,
        "protection": protection_inputs,
        "revoke": revoke_inputs,
    }
    answers_doc = {
        "version": 1,
        "seed": seed,
        "suite": split,
        "groups": group_answers,
        "protection": protection_answers,
        "revoke": revoke_answers,
    }
    return inputs_doc, answers_doc


def build_config() -> dict:
    return {
        "version": 1,
        "seed": DEFAULT_SEED,
        "generator": GENERATOR,
        "lexicon_conditions": {
            "K0": "exclude split targets and both aliases/near forms; base entries and frequencies unchanged",
            "K1": "include split targets only; base entries and frequencies unchanged",
            "K2": "include split targets and both aliases/near forms; base entries and frequencies unchanged",
            "main_condition": "K0",
        },
        "alignment_budget": {
            "max_expansion_graphemes_per_side": 16,
            "max_schemes_per_change": 32,
        },
        "variants": {
            "A": "core alignment (raw Myers change ranges), no segmentation",
            "B": "enhanced alignment (ASCII/shared context), no segmentation",
            "C": "lightweight longest-match segmentation plus lexicon confirmation",
            "D": "empty-dictionary Jieba plus public lexicon, HMM off/on",
            "E": "full Jieba (embedded default dictionary) plus public lexicon, HMM off/on",
            "F": "candidate merge of C with D (F-cd) or E (F-ce), deduped by byte ranges, unified ranking/truncation, tie ambiguity abstains",
        },
        "challenger_configs": [
            "D-nohmm", "D-hmm", "E-nohmm", "E-hmm",
            "F-cd-nohmm", "F-cd-hmm", "F-ce-nohmm", "F-ce-hmm",
        ],
        "selection": {
            "suite": "validation",
            "metric_order": [
                "zh_k0_main_extraction_exact_family_mean",
                "zh_k0_cross_sentence_success",
                "validation_k0_negative_false_edits_ascending",
                "p95_ms_ascending",
                "config_name_ascending",
            ],
            "exclude": "any protection violation, revoke/pause violation, reverse learning, or reconstruction/attribution failure",
        },
        "bootstrap": {
            "seed": 2026122102,
            "resamples": 10000,
            "quantiles": [0.025, 0.975],
            "zh_strata_families_per_resample": 30,
            "exploratory_if_validation_ci_width_gt_pp": 4.0,
        },
        "decision_rules": {
            "pilot_support": {
                "zh_k0_main_extraction_diff_pp_min": 2.0,
                "zh_k0_main_extraction_ci_lower_gt": 0.0,
                "zh_k0_cross_sentence_success_drop_pp_max": 1.0,
                "en_k0_extraction_drop_pp_max": 1.0,
                "mixed_k0_extraction_drop_pp_max": 1.0,
                "negative_false_edits_increase_max": 0,
                "safety_and_reconstruction_violations_max": 0,
            },
            "no_advance": "safety/degradation limit triggered, or main difference CI upper bound < 2 pp",
            "insufficient": "otherwise, including meaningful gain only with known lexicon, few families, or diagnostic configurations",
            "performance_gate": "unverified performance or P95 over 50 ms at 1000 rules must not recommend default rollout",
        },
    }


def _flatten_templates() -> tuple[set[str], set[str]]:
    out: dict[str, set[str]] = {"validation": set(), "test": set()}
    for split in SUITES:
        for group in (TEACH_TEMPLATES[split], POSITIVE_TEMPLATES[split], NEGATIVE_TEMPLATES[split]):
            out[split].update(group)
        for pair in MULTI_EDIT_TEMPLATES[split]:
            out[split].update(pair)
        out[split].update(EN_TEACH_TEMPLATES[split])
        out[split].update(EN_POSITIVE_TEMPLATES[split])
        out[split].update(EN_NEGATIVE_TEMPLATES[split])
        out[split].update(MIXED_TEACH_TEMPLATES[split])
        out[split].update(MIXED_POSITIVE_TEMPLATES[split])
        out[split].update(MIXED_NEGATIVE_TEMPLATES[split])
    return out["validation"], out["test"]


def validate_dataset(out_dir: Path, expected_manifest: dict | None = None) -> dict:
    manifest_path = out_dir / "manifest.json"
    if not manifest_path.is_file():
        raise DatasetError("missing manifest.json")
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if manifest.get("version") != 1 or manifest.get("seed") != DEFAULT_SEED:
        raise DatasetError("manifest version or seed mismatch")
    for name, digest in manifest.get("files", {}).items():
        path = out_dir / name
        if not path.is_file():
            raise DatasetError(f"missing file {name}")
        actual = sha256_bytes(path.read_bytes())
        if actual != digest:
            raise DatasetError(f"checksum mismatch for {name}")
    load = lambda name: json.loads((out_dir / name).read_text(encoding="utf-8"))
    terms_doc = load("terms.json")
    config = load("config.json")

    expected_counts = {
        "validation": {
            "families_zh": 50, "families_en": 20, "families_mixed": 30,
            "groups_zh": 100, "groups_en": 40, "groups_mixed": 60,
            "groups_total": 200, "protection": 20, "revoke": 20, "inputs": 640,
        },
        "test": {
            "families_zh": 150, "families_en": 50, "families_mixed": 100,
            "groups_zh": 300, "groups_en": 100, "groups_mixed": 200,
            "groups_total": 600, "protection": 50, "revoke": 50, "inputs": 1900,
        },
    }
    all_text_seen: dict[str, str] = {}
    all_ids: set[str] = set()
    targets_by_split: dict[str, set[str]] = {s: set() for s in SUITES}
    forms_by_split: dict[str, set[str]] = {s: set() for s in SUITES}
    all_term_targets: set[str] = set()
    checks: dict[str, str] = {}

    def claim_text(text: str, item_id: str) -> None:
        normalized = normalize_sentence(text)
        if normalized in all_text_seen:
            raise DatasetError(
                f"duplicate normalized sentence {item_id} and {all_text_seen[normalized]}"
            )
        all_text_seen[normalized] = item_id

    def claim_id(item_id: str) -> None:
        if item_id in all_ids:
            raise DatasetError(f"duplicate id {item_id}")
        all_ids.add(item_id)

    for filename in ("inputs_validation.json", "answers_validation.json",
                     "inputs_test.json", "answers_test.json"):
        if not (out_dir / filename).is_file():
            raise DatasetError(f"missing {filename}")

    for split in SUITES:
        inputs = load(f"inputs_{split}.json")
        answers = load(f"answers_{split}.json")
        if inputs["seed"] != DEFAULT_SEED or answers["seed"] != DEFAULT_SEED:
            raise DatasetError("split seed mismatch")
        groups_by_category: dict[str, int] = {}
        groups_by_group: dict[str, int] = {}
        for group in inputs["groups"]:
            gid = group["group_id"]
            claim_id(gid)
            if gid not in answers["groups"]:
                raise DatasetError(f"missing answer for group {gid}")
            ans = answers["groups"][gid]
            groups_by_group[group["group"]] = groups_by_group.get(group["group"], 0) + 1
            groups_by_category[group["category"]] = groups_by_category.get(group["category"], 0) + 1
            for key in ("group", "category", "stratum", "family_id"):
                if group[key] != ans[key]:
                    raise DatasetError(f"input/answer metadata mismatch {gid} {key}")
            teaching = group["teaching"]
            for tid in (teaching["id"], group["positive"]["id"], group["negative"]["id"]):
                claim_id(tid)
            before, after = teaching["before"], teaching["after"]
            wrong, term = ans["wrong"], ans["term"]
            if wrong == term or not wrong or not term:
                raise DatasetError(f"invalid pair in {gid}")
            if before.count(wrong) != 1 or after.count(term) != 1:
                raise DatasetError(f"teaching occurrence mismatch in {gid}")
            if term in before.replace(wrong, ""):
                raise DatasetError(f"teaching target leakage in {gid}")
            for mapping in ans["expected_mappings"]:
                for key_text, key_range in (("from", "before_bytes"), ("to", "after_bytes")):
                    start, end = mapping[key_range]
                    source = before if key_text == "from" else after
                    text = mapping[key_text]
                    raw = source.encode("utf-8")
                    if start < 0 or end > len(raw) or raw[start:end].decode("utf-8") != text:
                        raise DatasetError(f"bad UTF-8 byte range in {gid} {key_text}")
            for preserve in ans["preserve_edits"]:
                for key_text, key_range, source in (
                    ("before_text", "before_bytes", before),
                    ("after_text", "after_bytes", after),
                ):
                    start, end = preserve[key_range]
                    if source.encode("utf-8")[start:end].decode("utf-8") != preserve[key_text]:
                        raise DatasetError(f"bad preserve range in {gid}")
            # Reconstruct the expected after text from before + annotated edits.
            edits = []
            for mapping in ans["expected_mappings"]:
                edits.append((
                    mapping["before_bytes"][0],
                    mapping["before_bytes"][1],
                    mapping["to"],
                ))
            for preserve in ans["preserve_edits"]:
                edits.append((
                    preserve["before_bytes"][0],
                    preserve["before_bytes"][1],
                    preserve["after_text"],
                ))
            edits.sort()
            raw_before = before.encode("utf-8")
            cursor = 0
            pieces: list[bytes] = []
            for start, end, replacement in edits:
                if start < cursor:
                    raise DatasetError(f"overlapping annotated edits in {gid}")
                pieces.append(raw_before[cursor:start])
                pieces.append(replacement.encode("utf-8"))
                cursor = end
            pieces.append(raw_before[cursor:])
            if b"".join(pieces).decode("utf-8") != after:
                raise DatasetError(f"annotated edits do not reconstruct after in {gid}")
            pos = group["positive"]["sentence"]
            neg = group["negative"]["sentence"]
            if pos.count(wrong) != 1 or pos == before:
                raise DatasetError(f"positive sentence invalid in {gid}")
            if ans["positive_expected"] != pos.replace(wrong, term, 1):
                raise DatasetError(f"positive expected mismatch in {gid}")
            if neg.count(wrong) != 0 or neg.count(ans["trap"]) != 1:
                raise DatasetError(f"negative sentence invalid in {gid}")
            if ans["negative_expected"] != neg:
                raise DatasetError(f"negative expected mismatch in {gid}")
            for text in (before, after, pos, ans["positive_expected"], neg):
                claim_text(text, gid)
            targets_by_split[split].add(term)
            for form in terms_doc["families"]:
                pass
            terms_match = [
                f for f in terms_doc["families"]
                if f["family_id"] == group["family_id"]
            ]
            if len(terms_match) != 1:
                raise DatasetError(f"family not found {group['family_id']}")
            form = terms_match[0]["forms"][group["form_index"] - 1]
            if form != wrong or terms_match[0]["term"] != term:
                raise DatasetError(f"family form mismatch {gid}")
            forms_by_split[split].add(wrong)

        # Protection items.
        for item in inputs["protection"]:
            item_id = item["id"]
            claim_id(item_id)
            ans = answers["protection"][item_id]
            wrong, term = ans["wrong"], ans["term"]
            before, after = item["before"], item["after"]
            if before.count(wrong) != 1 or after != before.replace(wrong, term, 1):
                raise DatasetError(f"protection sentence invalid {item_id}")
            start, end = ans["wrong_bytes"]
            if before.encode("utf-8")[start:end].decode("utf-8") != wrong:
                raise DatasetError(f"protection bytes invalid {item_id}")
            claim_text(before, item_id)
            claim_text(after, item_id)

        # Revoke items.
        for item in inputs["revoke"]:
            item_id = item["id"]
            claim_id(item_id)
            ans = answers["revoke"][item_id]
            display, restored = item["display_sentence"], item["restored_sentence"]
            term, source = ans["target"], ans["source"]
            if display.count(term) != 1 or restored != display.replace(term, source, 1):
                raise DatasetError(f"revoke sentence invalid {item_id}")
            if source in display or restored.count(source) != 1:
                raise DatasetError(f"revoke source leakage {item_id}")
            start, end = item["display_bytes"]
            if display.encode("utf-8")[start:end].decode("utf-8") != term:
                raise DatasetError(f"revoke bytes invalid {item_id}")
            claim_text(display, item_id)
            claim_text(restored, item_id)

        counts = expected_counts[split]
        if len({g["family_id"] for g in inputs["groups"]}) != (
            counts["families_zh"] + counts["families_en"] + counts["families_mixed"]
        ):
            raise DatasetError(f"family count mismatch {split}")
        if groups_by_group != {
            "zh": counts["groups_zh"], "en": counts["groups_en"], "mixed": counts["groups_mixed"]
        }:
            raise DatasetError(f"group counts mismatch {split}: {groups_by_group}")
        if len(inputs["groups"]) != counts["groups_total"]:
            raise DatasetError(f"total groups mismatch {split}")
        if len(inputs["protection"]) != counts["protection"]:
            raise DatasetError(f"protection count mismatch {split}")
        if len(inputs["revoke"]) != counts["revoke"]:
            raise DatasetError(f"revoke count mismatch {split}")
        total_inputs = len(inputs["groups"]) * 3 + len(inputs["protection"]) + len(inputs["revoke"])
        if total_inputs != counts["inputs"]:
            raise DatasetError(f"input total mismatch {split}: {total_inputs}")
        if split == "validation":
            for category in ("homophone", "missing_extra", "boundary", "long_compound", "multi_edit"):
                if groups_by_category.get(category) != 20:
                    raise DatasetError(f"validation stratum count mismatch {category}")
        else:
            for category in ("homophone", "missing_extra", "boundary", "long_compound", "multi_edit"):
                if groups_by_category.get(category) != 60:
                    raise DatasetError(f"test stratum count mismatch {category}")

    if targets_by_split["validation"] & targets_by_split["test"]:
        raise DatasetError("validation/test target families overlap")
    if forms_by_split["validation"] & forms_by_split["test"]:
        raise DatasetError("validation/test alias/near forms overlap")
    if targets_by_split["validation"] & forms_by_split["test"] or targets_by_split["test"] & forms_by_split["validation"]:
        raise DatasetError("target/alias overlap across splits")
    all_term_targets = targets_by_split["validation"] | targets_by_split["test"]
    for split in SUITES:
        if forms_by_split[split] & all_term_targets:
            raise DatasetError(f"alias equals target in {split}")
        docs = [load(f"lexicons/{split}_k{level}.json") for level in (0, 1, 2)]
        words = [
            {w["word"]: w["freq"] for w in doc["words"]}
            for doc in docs
        ]
        k0, k1, k2 = words
        if not set(k0) <= set(k1) <= set(k2):
            raise DatasetError(f"lexicon conditions not monotonic {split}")
        for word, freq in k0.items():
            if k1.get(word) != freq or k2.get(word) != freq:
                raise DatasetError(f"base lexicon entry changed across conditions {split}: {word}")
        split_targets = targets_by_split[split]
        split_forms = forms_by_split[split]
        if set(k1) - set(k0) != split_targets:
            raise DatasetError(f"K1 additions mismatch {split}")
        if set(k2) - set(k1) != split_forms:
            raise DatasetError(f"K2 additions mismatch {split}")
        for word in split_targets:
            if k1[word] != 1000:
                raise DatasetError(f"target frequency mismatch {split}: {word}")
        for word in split_forms:
            if k2[word] != 800:
                raise DatasetError(f"alias frequency mismatch {split}: {word}")
        other_terms = {r["term"] for r in terms_doc["families"] if r["suite"] != split}
        other_forms = {f for r in terms_doc["families"] if r["suite"] != split for f in r["forms"]}
        if set(k0) & (other_terms | other_forms | split_targets | split_forms):
            raise DatasetError(f"leak into K0 {split}")
        if set(k1) & (other_terms | other_forms | split_forms):
            raise DatasetError(f"leak into K1 {split}")
        if set(k2) & (other_terms | other_forms):
            raise DatasetError(f"cross-split leak into K2 {split}")
        normalized_base = {_normalized_word(w) for w in k0}
        forbidden_k0_norm = {_normalized_word(w) for w in split_targets | split_forms | other_terms | other_forms}
        if normalized_base & forbidden_k0_norm:
            raise DatasetError(f"normalized variant leakage in K0 {split}")
        normalized_k1 = {_normalized_word(w) for w in k1}
        if normalized_k1 & {_normalized_word(w) for w in split_forms}:
            raise DatasetError(f"normalized alias leakage in K1 {split}")
    val_templates, test_templates = _flatten_templates()
    if val_templates & test_templates:
        raise DatasetError("validation/test template families overlap")

    checks = {
        "duplicate_ids": "pass",
        "duplicate_normalized_sentences": "pass",
        "byte_ranges_reconstruct_annotations": "pass",
        "three_sentence_contexts_distinct": "pass",
        "counts_match_locked_spec": "pass",
        "validation_test_family_isolation": "pass",
        "template_family_isolation": "pass",
        "lexicon_conditions_k0_k1_k2": "pass",
        "lexicon_normalized_variant_leakage": "pass",
    }
    if expected_manifest is not None and expected_manifest.get("counts") != manifest.get("counts"):
        raise DatasetError("manifest counts mismatch")
    if config.get("seed") != DEFAULT_SEED:
        raise DatasetError("config seed mismatch")
    return {"manifest": manifest, "config": config, "terms": terms_doc, "checks": checks}


def generate(out_dir: Path) -> dict:
    out_dir.mkdir(parents=True, exist_ok=True)
    records, targets, used_forms = build_family_records(DEFAULT_SEED)
    terms_doc = build_terms_doc(records, DEFAULT_SEED)
    lexicons = build_lexicons(records)
    config = build_config()

    inputs_docs: dict[str, dict] = {}
    answers_docs: dict[str, dict] = {}
    for split in SUITES:
        inputs_docs[split], answers_docs[split] = build_split_dataset(
            DEFAULT_SEED, split, records, targets, used_forms
        )

    files_text: dict[str, str] = {}
    files_text["terms.json"] = dump_json(terms_doc)
    files_text["config.json"] = dump_json(config)
    for split in SUITES:
        files_text[f"inputs_{split}.json"] = dump_json(inputs_docs[split])
        files_text[f"answers_{split}.json"] = dump_json(answers_docs[split])
        for level in ("K0", "K1", "K2"):
            files_text[f"lexicons/{split}_{level.lower()}.json"] = dump_json(
                lexicons[split][level]
            )
    for name, text in files_text.items():
        path = out_dir / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    counts = {}
    for split in SUITES:
        inputs = inputs_docs[split]
        ans = answers_docs[split]
        by_group: dict[str, int] = {}
        by_category: dict[str, int] = {}
        for group in inputs["groups"]:
            by_group[group["group"]] = by_group.get(group["group"], 0) + 1
            by_category[group["category"]] = by_category.get(group["category"], 0) + 1
        families_by_group: dict[str, int] = {}
        for fam in terms_doc["families"]:
            if fam["suite"] == split:
                families_by_group[fam["group"]] = families_by_group.get(fam["group"], 0) + 1
        counts[split] = {
            "families_zh": families_by_group.get("zh", 0),
            "families_en": families_by_group.get("en", 0),
            "families_mixed": families_by_group.get("mixed", 0),
            "groups_zh": by_group.get("zh", 0),
            "groups_en": by_group.get("en", 0),
            "groups_mixed": by_group.get("mixed", 0),
            "groups_total": len(inputs["groups"]),
            "groups_by_category": by_category,
            "teaching": len(inputs["groups"]),
            "positive": len(inputs["groups"]),
            "negative": len(inputs["groups"]),
            "protection": len(inputs["protection"]),
            "revoke": len(inputs["revoke"]),
            "inputs": len(inputs["groups"]) * 3 + len(inputs["protection"]) + len(inputs["revoke"]),
        }
    manifest = {
        "version": 1,
        "seed": DEFAULT_SEED,
        "generator": GENERATOR,
        "description": "Sealed synthetic Jieba Chinese re-evaluation dataset; no real speech or personal data.",
        "counts": counts,
        "term_family_isolation": {
            "validation": "100 disjoint term families reserved for selection",
            "test": "300 disjoint term families used for the one-shot held-out evaluation",
        },
        "template_family_isolation": "validation and test use disjoint sentence template strings and slot pools",
        "files": {name: sha256_bytes(text.encode("utf-8")) for name, text in files_text.items()},
        "notes": "Test answers live only in answers_test.json for the Python scorer.",
    }
    manifest_text = dump_json(manifest)
    (out_dir / "manifest.json").write_text(manifest_text, encoding="utf-8")
    result = validate_dataset(out_dir, manifest)
    return {"ok": True, "out": str(out_dir), "counts": counts, "checks": result["checks"]}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out",
        type=Path,
        default=Path(__file__).resolve().parent.parent / "testdata/jieba-reeval",
    )
    parser.add_argument("--check", action="store_true", help="validate existing sealed dataset")
    args = parser.parse_args(argv)
    try:
        if args.check:
            result = validate_dataset(args.out)
            print(json.dumps({"ok": True, "counts": result["manifest"]["counts"], "checks": result["checks"]}, ensure_ascii=False))
        else:
            result = generate(args.out)
            print(json.dumps(result, ensure_ascii=False))
    except DatasetError as exc:
        print(f"generate_jieba_reeval: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())



