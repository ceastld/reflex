//! EaClip 工具页只展示固定的插件动作。没有绑定编号，不复用普通卡片的回车目标。
use super::*;
use crate::eaclip::Verb;
use omnitrigger_core::WindowRole;

/// 顶部菜单之外的直连动作。前九项保留原编号，禁用某一项不会让后续数字键移位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelTool {
    SearchToggle,
    Bookmarks,
    ReopenList,
    OpenFavorites,
    SearchFavorites,
    NewNote,
    CollectSelection,
    SavePageLink,
    SaveSelectedFiles,
    SaveSelectedLink,
    SaveTypedLink,
}

impl PanelTool {
    pub(crate) const ALL: [Self; SLOT_KEYS + 2] = [
        Self::SearchToggle,
        Self::Bookmarks,
        Self::ReopenList,
        Self::OpenFavorites,
        Self::SearchFavorites,
        Self::NewNote,
        Self::CollectSelection,
        Self::SavePageLink,
        Self::SaveSelectedFiles,
        Self::SaveSelectedLink,
        Self::SaveTypedLink,
    ];

    pub(crate) fn verb(self) -> Verb {
        match self {
            Self::SearchToggle => Verb::SearchToggle,
            Self::Bookmarks => Verb::Bookmarks,
            Self::ReopenList => Verb::ReopenList,
            Self::OpenFavorites => Verb::OpenFavorites,
            Self::SearchFavorites => Verb::SearchFavorites,
            Self::NewNote => Verb::NewNote,
            Self::CollectSelection => Verb::CollectSelection,
            Self::SavePageLink => Verb::SavePageLink,
            Self::SaveSelectedFiles => Verb::SaveSelectedFiles,
            Self::SaveSelectedLink => Verb::SaveSelectedLink,
            Self::SaveTypedLink => Verb::SaveTypedLink,
        }
    }

    pub(super) fn label(self) -> &'static str {
        self.verb().wheel_label()
    }

    pub(super) fn alias(self) -> &'static str {
        match self {
            Self::SearchToggle => "jhss",
            Self::Bookmarks => "sqcd",
            Self::ReopenList => "cklb",
            Self::OpenFavorites => "dksc",
            Self::SearchFavorites => "sssc",
            Self::NewNote => "xjbj",
            Self::CollectSelection => "xzsc",
            Self::SavePageLink => "wysc",
            Self::SaveSelectedFiles => "wjsc",
            Self::SaveSelectedLink => "xzlj",
            Self::SaveTypedLink => "sdscwz",
        }
    }

    pub(super) fn hint(self) -> &'static str {
        match self {
            Self::SearchToggle => "打开或收起 EaClip 聚合搜索",
            Self::Bookmarks => "打开 EaClip 书签菜单，浏览器连接由 EaClip 管理",
            Self::ReopenList => "查看可重开的项目，在列表中选择",
            Self::OpenFavorites => "打开 EaClip 收藏并定位到搜索框",
            Self::SearchFavorites => "在 EaClip 聚合搜索中查找收藏",
            Self::NewNote => "打开空白草稿，不读剪贴板。需 EaClip 0.34.13 或更新的 GPUI 版",
            Self::CollectSelection => "仅读取原窗口选中文字，在 EaClip 确认保存。不发送 Ctrl+C",
            Self::SavePageLink => "读取 Chrome 当前页的标题和完整网址，核对后再保存",
            Self::SaveSelectedFiles => "核对后只收藏资源管理器或桌面的选中路径，不复制文件内容",
            Self::SaveSelectedLink => {
                "仅读取原窗口中选中的一个 HTTP(S) 网址，核对后保存，不改剪贴板"
            }
            Self::SaveTypedLink => "手动输入 HTTP(S) 网址，核对后保存，不读剪贴板和选区",
        }
    }

    pub(crate) fn target_issue(self, app: &PanelApplication) -> Option<&'static str> {
        let process = app.process.as_deref().unwrap_or_default();
        match self {
            Self::SavePageLink
                if !process.eq_ignore_ascii_case("chrome.exe")
                    || app.role != WindowRole::Application =>
            {
                Some("请从 Chrome 打开")
            }
            Self::SaveSelectedFiles
                if !process.eq_ignore_ascii_case("explorer.exe")
                    || !matches!(app.role, WindowRole::Application | WindowRole::Desktop) =>
            {
                Some("请从桌面或资源管理器打开")
            }
            _ => None,
        }
    }
}

impl PanelDirect {
    pub(crate) fn tools() -> impl Iterator<Item = Self> {
        let (numbered, more) = PanelTool::ALL.split_at(SLOT_KEYS);
        numbered
            .iter()
            .copied()
            .map(Self::Tool)
            .chain(Self::MENUS)
            .chain(more.iter().copied().map(Self::Tool))
    }

    pub(super) fn tool_for(query: &str) -> Option<Self> {
        let verb = Verb::exact_query(query)?;
        Self::tools().find(|action| action.verb() == verb)
    }

    fn matches_tool(self, query: &str) -> bool {
        self.label().contains(query)
            || self.alias().contains(query)
            || self.verb().wheel_label().contains(query)
            || matches!(
                (self, query),
                (Self::Tool(PanelTool::SavePageLink), "网页收藏" | "网址")
                    | (Self::Tool(PanelTool::CollectSelection), "文字" | "选中文字")
                    | (
                        Self::Tool(PanelTool::SaveSelectedFiles),
                        "路径" | "文件收藏"
                    )
            )
    }
}

impl PanelContext {
    fn tool_issue(&self, tool: PanelDirect) -> Option<&'static str> {
        let Some(buttons) = self
            .direct
            .filter(|buttons| self.direct_queries && buttons.generation == self.generation)
        else {
            return Some("EaClip 暂不可用");
        };
        if tool.verb().reviews_favorite() {
            if buttons.review_busy {
                return Some("请先完成上次核对");
            }
            if tool.verb().needs_page_connector() && !buttons.connector {
                return Some("需要浏览器连接器");
            }
        } else if buttons.busy {
            return Some("EaClip 正忙");
        }
        match tool {
            PanelDirect::Tool(tool) => tool.target_issue(&self.target.foreground),
            _ => None,
        }
    }
}

impl TriggerPanel {
    pub(super) fn tools_available(&self) -> bool {
        self.context.direct_queries
            && self
                .context
                .direct
                .is_some_and(|buttons| buttons.generation == self.context.generation)
    }

    pub(super) fn tools_switch(&self, cx: &mut Context<Self>) -> Div {
        let generation = self.context.generation;
        let open = self.tools_open;
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .when(open, |el| {
                el.child(div().text_color(rgb(theme::ACCENT)).child("EaClip"))
            })
            .child(
                small(button(
                    ("panel-tools", generation),
                    if open { "返回动作" } else { "EaClip" },
                    Tone::Secondary,
                    true,
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if generation == this.context.generation && open == this.tools_open {
                        this.toggle_tools(cx);
                    }
                })),
            )
    }

    pub(super) fn toggle_tools(&mut self, cx: &mut Context<Self>) {
        if !self.visible
            || self.closing
            || (!self.tools_open && !self.tools_available())
            || self.search.read(cx).is_composing()
        {
            return;
        }
        self.tools_open = !self.tools_open;
        // 先输入再切入 EaClip 时也能直接确认，取输入框实时值以处理晚到的通知。
        let input = self.search.read(cx).text_ref();
        if self.tools_open && PanelDirect::tool_for(input).is_some() {
            self.query = input.to_owned();
        } else {
            self.search.update(cx, |input, cx| input.set_text("", cx));
            self.query.clear();
        }
        self.reset_results();
        cx.notify();
    }

    // 只在用户已切入工具页时预选。空查询和模糊匹配必须明确点选或按编号。
    pub(super) fn exact_tool(&self) -> Option<PanelDirect> {
        if !self.tools_open {
            return None;
        }
        PanelDirect::tool_for(&self.query)
    }

    pub(super) fn tool_results(&self) -> Vec<PanelDirect> {
        let query = self.query.trim().to_ascii_lowercase();
        let exact = self.exact_tool();
        exact
            .into_iter()
            .chain(
                PanelDirect::tools()
                    .filter(|&tool| Some(tool) != exact && tool.matches_tool(&query)),
            )
            .collect()
    }

    pub(super) fn tool_issue(&self, tool: PanelDirect) -> Option<&'static str> {
        self.context.tool_issue(tool)
    }

    pub(super) fn refresh_tools(&mut self, next: &PanelContext, same_opening: bool) {
        if !self.tools_open {
            return;
        }
        // 不能在更新或停用后退回同一位置的普通卡片。
        if !same_opening
            || self.context.target.foreground != next.target.foreground
            || self.context.target.window != next.target.window
        {
            self.tool_press = None;
            self.tool_selection = None;
            return;
        }
        if self
            .tool_press
            .is_some_and(|(tool, _)| next.tool_issue(tool).is_some())
        {
            self.tool_press = None;
        }
        if self
            .tool_selection
            .and_then(|slot| self.tool_results().get(slot).copied())
            .is_some_and(|tool| next.tool_issue(tool) != self.tool_issue(tool))
        {
            self.tool_selection = None;
        }
    }

    fn can_run_tool(&self, tool: PanelDirect, generation: u64) -> bool {
        self.visible
            && !self.closing
            && self.tools_open
            && self.context.generation == generation
            && self.tool_issue(tool).is_none()
            && self.tool_results().contains(&tool)
    }

    fn tool_request(&self, tool: PanelDirect, generation: u64) -> Option<PanelRequest> {
        self.can_run_tool(tool, generation)
            .then(|| PanelRequest::Direct(tool, self.context.target.clone(), generation))
    }

    pub(super) fn press_tool(&mut self, tool: PanelDirect, generation: u64) {
        self.tool_press = self
            .can_run_tool(tool, generation)
            .then_some((tool, generation));
    }

    pub(super) fn take_tool(&mut self, tool: PanelDirect, generation: u64) -> Option<PanelRequest> {
        if self.tool_press.take()? != (tool, generation) {
            return None;
        }
        self.tool_request(tool, generation)
    }

    pub(super) fn handle_tool_key(
        &mut self,
        key: PanelKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let results = self.tool_results();
        let slot = match key {
            PanelKey::Escape if !self.query.is_empty() => {
                self.search.update(cx, |input, cx| input.set_text("", cx));
                self.set_query(String::new());
                cx.notify();
                return;
            }
            PanelKey::Escape => {
                self.toggle_tools(cx);
                return;
            }
            PanelKey::Move(direction) => {
                self.tool_selection = step(self.tool_selection, results.len(), direction);
                if let Some(index) = self.tool_selection {
                    self.smooth_scroll.cancel("panel-items");
                    self.scroll.scroll_to_item(index);
                }
                cx.notify();
                return;
            }
            PanelKey::Run => self.tool_selection,
            PanelKey::Slot(slot) => (slot < SLOT_KEYS).then_some(slot),
        };
        let Some(&tool) = slot.and_then(|index| results.get(index)) else {
            return;
        };
        if let Some(request) = self.tool_request(tool, self.context.generation) {
            self.request(request, window, cx);
        }
    }
}
