use super::*;

impl Workspace {
    pub(crate) fn check_trial_projection(&self, ticket: &Rc<WheelTrial>) {
        let wheel = self
            .wheels
            .wheels
            .iter()
            .find(|w| w.id == ticket.plan.wheel_id())
            .unwrap();
        let mut triggers =
            crate::service::TriggerService::new(Vec::new(), crate::service::SettingsFile);
        let mut ids = HashMap::new();
        let mut resolve = |process: &str, role| {
            let context = TargetContext {
                process: Some(process),
                role,
            };
            let mut view = ActiveWheel::for_target(
                wheel,
                &self.wheel_scenes,
                Some(process),
                context,
                &mut ids,
                &mut triggers,
            )
            .unwrap();
            let normal = view.clone();
            let result = view.apply_trial(
                ticket.clone(),
                wheel,
                &self.wheel_scenes,
                Some(process),
                context,
            );
            assert_eq!(normal.runtime_ids, view.runtime_ids);
            if result.is_err() {
                assert!(!view.is_trial());
                assert_eq!(normal.definition, view.definition);
            }
            result.map(|()| (normal, view))
        };
        assert!(resolve("chrome.exe", WindowRole::Unknown).is_err());
        assert!(resolve("code.exe", WindowRole::Application).is_err());
        let (normal, mut trial) = resolve("chrome.exe", WindowRole::Application).unwrap();
        assert!(trial.is_trial() && !normal.is_trial());
        let mask = &trial.trial.as_ref().unwrap().enabled;
        assert_eq!(mask.iter().filter(|&&on| on).count(), 3);
        let states = self.wheel_slot_states(&trial);
        for (i, &enabled) in mask.iter().enumerate() {
            let original = &normal.definition.slots[i];
            let projected = &trial.definition.slots[i];
            assert_eq!(projected.position, original.position);
            if enabled {
                assert!(crate::legacy_wheel::legacy_id(&original.action).is_some());
                assert!(matches!(
                    trial.selection(i).unwrap().2.action,
                    ActionSpec::Plugin(_)
                ));
                // 无法确认原窗口或伪造重开列表请求时不能提交。
                assert!(trial.click_selection(self, None, i, false).is_err());
                assert!(trial.click_selection(self, None, i, true).is_err());
            } else {
                assert!(trial.selection(i).is_err() && states[i].is_some());
                assert_eq!(projected.action, ActionSpec::Notification);
            }
        }
        let i = mask.iter().position(|&on| on).unwrap();
        trial.definition.slots[i].action = normal.definition.slots[i].action.clone();
        assert!(trial.selection(i).is_err());
        assert!(normal.selection(i).is_ok());
    }
}
