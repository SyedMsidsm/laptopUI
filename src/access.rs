//! Screen readers: tells Windows what is on Quanta's windows, by name, and lets them use it.
#![allow(non_snake_case, non_upper_case_globals)]
use crate::ui::{self, *};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::ClientToScreen,
        System::{Com::*, Ole::*, Variant::*},
        UI::Accessibility::*,
    },
    core::*,
};

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IInvokeProvider,
    IToggleProvider,
    IRangeValueProvider
)]
struct Node {
    h: isize,
    act: Option<Act>,
}
fn node<T: Interface>(h: isize, act: Option<Act>) -> Result<T> {
    let n: IUnknown = Node { h, act }.into();
    n.cast()
}
fn none<T>() -> Result<T> {
    Err(Error::empty())
}
fn gone<T>() -> Result<T> {
    Err(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into())
}
impl Node {
    fn view(&self) -> Result<View> {
        ui::view(self.h).map_or_else(gone, Ok)
    }
    fn item(&self) -> Result<Item> {
        let v = self.view()?;
        v.items
            .into_iter()
            .find(|i| Some(&i.act) == self.act.as_ref())
            .map_or_else(gone, Ok)
    }
    fn use_it(&self) -> Result<()> {
        push(Ev::Use(self.item()?.act));
        wake(self.h);
        Ok(())
    }
}
fn wake(h: isize) {
    let _ = unsafe {
        windows::Win32::UI::WindowsAndMessaging::PostMessageW(
            Some(HWND(h as *mut _)),
            0,
            WPARAM(0),
            LPARAM(0),
        )
    };
}
/// Asked by a screen reader for the first time.
pub fn answer(h: HWND, a: WPARAM, b: LPARAM) -> Option<LRESULT> {
    ui::view(h.0 as isize)?;
    let p: IRawElementProviderSimple = node(h.0 as isize, None).ok()?;
    Some(unsafe { UiaReturnRawElementProvider(h, a, b, &p) })
}
/// This window is gone. Without a word Windows keeps what it knows about it for ever.
pub fn forget(h: HWND) {
    unsafe { UiaReturnRawElementProvider(h, WPARAM(0), LPARAM(0), None) };
}
/// The keyboard moved to another thing.
pub fn focused(h: HWND, act: &Act) {
    if unsafe { UiaClientsAreListening() }.as_bool() {
        if let Ok(p) = node::<IRawElementProviderSimple>(h.0 as isize, Some(act.clone())) {
            let _ = unsafe { UiaRaiseAutomationEvent(&p, UIA_AutomationFocusChangedEventId) };
        }
    }
}

impl IRawElementProviderSimple_Impl for Node_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }
    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        let k = self.item()?.kind;
        let fits = match id {
            UIA_InvokePatternId => matches!(k, Kind::Button | Kind::Field | Kind::Text),
            UIA_TogglePatternId => matches!(k, Kind::Switch(_)),
            UIA_RangeValuePatternId => matches!(k, Kind::Slider(_)),
            _ => false,
        };
        if fits {
            node(self.h, self.act.clone())
        } else {
            none()
        }
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let v = self.view()?;
        let Some(a) = &self.act else {
            return Ok(match id {
                UIA_NamePropertyId => BSTR::from(v.name).into(),
                UIA_ControlTypePropertyId => (UIA_PaneControlTypeId.0 as i32).into(),
                _ => VARIANT::default(),
            });
        };
        let i = self.item()?;
        Ok(match id {
            UIA_NamePropertyId => BSTR::from(i.name).into(),
            UIA_AutomationIdPropertyId => BSTR::from(format!("{a:?}")).into(),
            UIA_IsPasswordPropertyId => (i.kind == Kind::Field).into(),
            UIA_ControlTypePropertyId => (match i.kind {
                Kind::Slider(_) => UIA_SliderControlTypeId,
                Kind::Field | Kind::Text => UIA_EditControlTypeId,
                _ => UIA_ButtonControlTypeId,
            }
            .0 as i32)
                .into(),
            UIA_IsControlElementPropertyId
            | UIA_IsContentElementPropertyId
            | UIA_IsEnabledPropertyId
            | UIA_IsKeyboardFocusablePropertyId => true.into(),
            UIA_HasKeyboardFocusPropertyId => (v.focus.as_ref() == Some(a)).into(),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        if self.act.is_none() {
            unsafe { UiaHostProviderFromHwnd(HWND(self.h as *mut _)) }
        } else {
            none()
        }
    }
}
/// The next one, or the one before. The same thing can be on a page twice. Only the first counts here, or a reader would go in circles for ever.
fn beside(all: &[Item], k: usize, next: bool) -> Option<&Item> {
    let first = |j: &usize| all.iter().position(|i| i.act == all[*j].act) == Some(*j);
    let j = if next {
        (k + 1..all.len()).find(first)
    } else {
        (0..k).rev().find(first)
    };
    all.get(j?)
}
impl IRawElementProviderFragment_Impl for Node_Impl {
    fn Navigate(&self, d: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let all = self.view()?.items;
        let to = |i: Option<&Item>| i.map_or_else(none, |i| node(self.h, Some(i.act.clone())));
        let Some(a) = &self.act else {
            return match d {
                NavigateDirection_FirstChild => to(all.first()),
                NavigateDirection_LastChild => to(beside(&all, all.len(), false)),
                _ => none(),
            };
        };
        let k = all.iter().position(|i| i.act == *a);
        match d {
            NavigateDirection_Parent => node(self.h, None),
            NavigateDirection_NextSibling => to(k.and_then(|k| beside(&all, k, true))),
            NavigateDirection_PreviousSibling => to(k.and_then(|k| beside(&all, k, false))),
            _ => none(),
        }
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let Some(a) = &self.act else {
            return Ok(std::ptr::null_mut());
        };
        let mark = format!("{a:?}")
            .bytes()
            .fold(7i32, |h, b| h.wrapping_mul(31).wrapping_add(b as i32));
        unsafe {
            let s = SafeArrayCreateVector(VT_I4, 0, 2);
            for (i, v) in [UiaAppendRuntimeId as i32, mark].iter().enumerate() {
                SafeArrayPutElement(s, &(i as i32), (v as *const i32).cast())?
            }
            Ok(s)
        }
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let v = self.view()?;
        if self.act.is_none() {
            return Ok(UiaRect::default());
        }
        let (r, s) = (self.item()?.r, v.scale);
        let mut p = POINT::default();
        let _ = unsafe { ClientToScreen(HWND(self.h as *mut _), &mut p) };
        Ok(UiaRect {
            left: (p.x as f32 + r.x * s) as f64,
            top: (p.y as f32 + r.y * s) as f64,
            width: (r.w * s) as f64,
            height: (r.h * s) as f64,
        })
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        node(self.h, None)
    }
}
impl IRawElementProviderFragmentRoot_Impl for Node_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let v = self.view()?;
        let mut p = POINT::default();
        let _ = unsafe { ClientToScreen(HWND(self.h as *mut _), &mut p) };
        node(
            self.h,
            ui::hit(
                self.h,
                (x as f32 - p.x as f32) / v.scale,
                (y as f32 - p.y as f32) / v.scale,
            )
            .map(|i| i.act),
        )
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        self.view()?
            .focus
            .map_or_else(none, |a| node(self.h, Some(a)))
    }
}
impl IInvokeProvider_Impl for Node_Impl {
    fn Invoke(&self) -> Result<()> {
        self.use_it()
    }
}
impl IToggleProvider_Impl for Node_Impl {
    fn Toggle(&self) -> Result<()> {
        self.use_it()
    }
    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(if self.item()?.kind == Kind::Switch(true) {
            ToggleState_On
        } else {
            ToggleState_Off
        })
    }
}
impl IRangeValueProvider_Impl for Node_Impl {
    fn SetValue(&self, v: f64) -> Result<()> {
        push(Ev::Set(self.item()?.act, v.clamp(0.0, 100.0) as u8));
        wake(self.h);
        Ok(())
    }
    fn Value(&self) -> Result<f64> {
        if let Kind::Slider(v) = self.item()?.kind {
            Ok(v as f64)
        } else {
            none()
        }
    }
    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }
    fn Maximum(&self) -> Result<f64> {
        Ok(100.0)
    }
    fn Minimum(&self) -> Result<f64> {
        Ok(0.0)
    }
    fn LargeChange(&self) -> Result<f64> {
        Ok(10.0)
    }
    fn SmallChange(&self) -> Result<f64> {
        Ok(2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::Rect;
    #[test]
    fn no_circles() {
        let one = |n| Item {
            act: Act::Do(0, n),
            r: Rect::new(0.0, 0.0, 1.0, 1.0),
            name: String::new(),
            kind: Kind::Button,
        };
        let all = [one(1), one(2), one(1), one(3), one(3)];
        let go = |k, next| beside(&all, k, next).map(|i| i.act.clone());
        assert_eq!(go(0, true), Some(Act::Do(0, 2)));
        assert_eq!(go(1, true), Some(Act::Do(0, 3)));
        assert_eq!(go(3, true), None);
        assert_eq!(go(all.len(), false), Some(Act::Do(0, 3)));
        assert_eq!(go(3, false), Some(Act::Do(0, 2)));
    }
}
