//! 专属动作暂时不可用时，仅阻止调用方明确标出的低优先级回退。
//! 不把失效规则注册成动作，不让它创建前缀、计时器、手势会话或消费输入。
use crate::{Activation, KeyboardMatching, ScreenRect, TriggerSpec, WindowRole, regions};
use std::collections::{BTreeMap, BTreeSet};

/// 随整份监听配置替换。空策略保持原有的匹配行为。
#[derive(Debug, Default, Clone)]
pub struct FallbackPolicy {
    /// 启用但暂不可执行的组合。只参与校验和范围计算。
    pub unavailable: Vec<TriggerSpec>,
    /// 只限制这些可用绑定，不影响其他动作。
    pub protected: BTreeSet<u64>,
}

impl TriggerSpec {
    /// 判断两条规则是否为同输入的专属规则与回退规则。
    /// 调用方负责判断当前应用范围是否同时命中，不按动作名、录制顺序或显示文本判断。
    pub fn shadows_fallback(&self, fallback: &Self) -> bool {
        self.guards_fallback(fallback) && !self.only_guards_retry(fallback)
    }

    fn only_guards_retry(&self, fallback: &Self) -> bool {
        matches!(
            (self.activation, fallback.activation),
            (Activation::Gesture { shape: a, .. }, Activation::Gesture { shape: b, .. })
                if !a.same_template(&b)
        )
    }

    /// 监听还要保留同一按钮上不同形状的专属规则。它们仅在完整笔迹命中时
    /// 阻止把松手偏移解释成旧动作，不影响该按钮上其他手势的正常使用。
    pub fn guards_fallback(&self, fallback: &Self) -> bool {
        if self.scope_priority() <= fallback.scope_priority()
            || self.held.len() != fallback.held.len()
            || !self.held.iter().all(|key| fallback.held.contains(key))
            || !regions::conditions_overlap(&self.conditions, &fallback.conditions)
        {
            return false;
        }
        // 匹配顺序不是输入的一部分。逐事件修饰策略与输入所有权则必须相同。
        let matching = match (self.keyboard.matching, fallback.keyboard.matching) {
            (
                KeyboardMatching::MouseSampled { policy: a, .. },
                KeyboardMatching::MouseSampled { policy: b, .. },
            ) => a == b,
            (KeyboardMatching::Captured { .. }, KeyboardMatching::Captured { .. }) => {
                self.keyboard.prefix() == fallback.keyboard.prefix()
            }
            (a, b) => std::mem::discriminant(&a) == std::mem::discriminant(&b),
        };
        if !matching {
            return false;
        }
        match (self.activation, fallback.activation) {
            (Activation::Gesture { button: a, .. }, Activation::Gesture { button: b, .. })
            | (Activation::Hold { button: a, .. }, Activation::Hold { button: b, .. })
            | (Activation::Drag { button: a, .. }, Activation::Drag { button: b, .. }) => a == b,
            (a, b) => a == b,
        }
    }
}

#[derive(Default)]
pub(crate) struct Guards {
    // 每条专属规则只保存一次。按下时按回退编号查找，手势形状留到松开时比较。
    scopes: Vec<Scope>,
    by_id: BTreeMap<u64, Vec<Guard>>,
}

#[derive(Clone, Copy)]
pub(crate) struct Guard {
    pub(crate) scope: usize,
    pub(crate) retry_only: bool,
}

struct Scope {
    spec: TriggerSpec,
    active: bool,
}

impl Guards {
    pub(crate) fn compile(bindings: &[TriggerSpec], policy: FallbackPolicy) -> Self {
        let mut result = Self::default();
        if policy.protected.is_empty() || policy.unavailable.is_empty() {
            return result;
        }
        for rule in policy.unavailable {
            let index = result.scopes.len();
            let mut used = false;
            for fallback in bindings {
                if policy.protected.contains(&fallback.id)
                    && rule.guards_fallback(fallback)
                    && rule.scopes_overlap(fallback)
                {
                    result.by_id.entry(fallback.id).or_default().push(Guard {
                        scope: index,
                        retry_only: rule.only_guards_retry(fallback),
                    });
                    used = true;
                }
            }
            if used {
                result.scopes.push(Scope {
                    spec: rule,
                    active: false,
                });
            }
        }
        result
    }

    pub(crate) fn needs_process(&self) -> bool {
        self.specs().any(|s| !s.process_scope.is_global())
    }

    pub(crate) fn needs_pointer(&self) -> bool {
        self.specs().any(|s| !s.pointer_scope.is_global())
    }

    pub(crate) fn needs_role(&self) -> bool {
        self.specs()
            .any(|s| s.process_scope.needs_role() || s.pointer_scope.needs_role())
    }

    pub(crate) fn update(
        &mut self,
        process: Option<&str>,
        role: WindowRole,
        pointer: Option<&str>,
        pointer_role: WindowRole,
    ) {
        // 已知某一维不在范围内即可放行。相关身份未知时不推断可用回退。
        let possible = |scope: &crate::ProcessScope, name: Option<&str>, role: WindowRole| {
            name.is_none()
                || (scope.needs_role() && role == WindowRole::Unknown)
                || scope.matches_context(name, role)
        };
        for scope in &mut self.scopes {
            scope.active = possible(&scope.spec.process_scope, process, role)
                && possible(&scope.spec.pointer_scope, pointer, pointer_role);
        }
    }

    pub(crate) fn specs(&self) -> impl Iterator<Item = &TriggerSpec> {
        self.scopes.iter().map(|s| &s.spec)
    }

    pub(crate) fn matching<'a>(
        &'a self,
        id: u64,
        point: Option<(i32, i32)>,
        screens: &'a [ScreenRect],
    ) -> impl Iterator<Item = Guard> + 'a {
        self.by_id
            .get(&id)
            .into_iter()
            .flatten()
            .copied()
            .filter(move |guard| {
                let scope = &self.scopes[guard.scope];
                scope.active
                    && scope
                        .spec
                        .conditions
                        .iter()
                        .all(|c| c.matches(point, screens))
            })
    }

    pub(crate) fn blocks(
        &self,
        id: u64,
        point: Option<(i32, i32)>,
        screens: &[ScreenRect],
    ) -> bool {
        !self.by_id.is_empty()
            && self
                .matching(id, point, screens)
                .any(|guard| !guard.retry_only)
    }

    pub(crate) fn blocks_retry(
        &self,
        id: u64,
        matches: impl Fn(usize, &TriggerSpec) -> bool,
    ) -> bool {
        self.by_id.get(&id).is_some_and(|guards| {
            guards
                .iter()
                .any(|g| g.retry_only && matches(g.scope, &self.scopes[g.scope].spec))
        })
    }

    pub(crate) fn tracks_pointer(&self, id: u64) -> bool {
        self.by_id.get(&id).is_some_and(|indexes| {
            indexes.iter().any(|guard| {
                let spec = &self.scopes[guard.scope].spec;
                !spec.pointer_scope.is_global() || !spec.conditions.is_empty()
            })
        })
    }
}
