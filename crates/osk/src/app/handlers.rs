use super::*;

impl Dispatch<ZwpInputMethodManagerV2, ()> for App {
    fn event(
        _: &mut Self,
        _: &ZwpInputMethodManagerV2,
        _: <ZwpInputMethodManagerV2 as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpVirtualKeyboardManagerV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &ZwpVirtualKeyboardManagerV1,
        _: <ZwpVirtualKeyboardManagerV1 as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpVirtualKeyboardV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &ZwpVirtualKeyboardV1,
        _: <ZwpVirtualKeyboardV1 as smithay_client_toolkit::reexports::client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwpInputMethodV2, ()> for App {
    fn event(
        app: &mut Self,
        _: &ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_input_method_v2::Event;
        if debug() {
            eprintln!("[pop-osk] input_method : {event:?}");
        }
        match event {
            Event::Activate => {
                app.im_pending = ImPending {
                    active: true,
                    activated: true,
                    ..ImPending::default()
                }
            }
            Event::Deactivate => app.im_pending.active = false,
            Event::SurroundingText { text, cursor, .. } => {
                app.im_pending.surrounding = Some((text, cursor))
            }
            Event::ContentType { hint, purpose } => {
                app.im_pending.hint = hint;
                app.im_pending.purpose = purpose;
            }
            Event::TextChangeCause { .. } => {}
            Event::Done => app.im_done(),
            Event::Unavailable => {
                eprintln!(
                    "[pop-osk] input method unavailable (another one — IBus, fcitx — holds it): \
                     no automatic appearance, manual button and virtual keys only"
                );
                if let Some(im) = app.im.take() {
                    im.destroy();
                }
                app.im_active = false;
                app.ui.im_active = false;
            }
        }
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        if let Some(s) = self.surf.as_mut() {
            if s.layer.wl_surface() == surface && s.scale != new_factor.max(1) {
                s.scale = new_factor.max(1);
                surface.set_buffer_scale(s.scale);
                self.draw();
            }
        }
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {}
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        output: &wl_output::WlOutput,
    ) {
        if let Some(s) = self
            .surf
            .as_mut()
            .filter(|s| s.layer.wl_surface() == surface)
        {
            s.output = Some(output.clone());
            if debug() {
                eprintln!("[pop-osk] output chosen by the compositor");
            }
            self.resize_surface();
        }
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        // Screen rotation (tablet mode): the keyboard height follows.
        self.resize_surface();
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if self.surf.as_ref().is_some_and(|s| &s.layer == layer) {
            let change = self.vis.hide();
            self.apply(change);
            self.hide_surface();
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let Some(s) = self.surf.as_mut() else {
            return;
        };
        if &s.layer != layer {
            return;
        }
        if configure.new_size.0 != 0 {
            s.w = configure.new_size.0;
        }
        if configure.new_size.1 != 0 {
            s.h = configure.new_size.1;
        }
        s.configured = true;
        if debug() {
            eprintln!(
                "[pop-osk] configure: {}x{} (scale {}, requested {:?})",
                s.w, s.h, s.scale, configure.new_size
            );
        }
        let t = Instant::now();
        self.draw();
        if debug() {
            eprintln!("[pop-osk] first draw: {:?}", t.elapsed());
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        self.setup_seat(&seat);
    }
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        // Depending on timing, `new_seat` was not called for a seat present from the start: the first capability is enough to create the input method.
        self.setup_seat(&seat);
        match capability {
            Capability::Pointer if self.pointer.is_none() => {
                self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
            }
            Capability::Touch if self.touch.is_none() => {
                self.touch = self.seat_state.get_touch(qh, &seat).ok();
            }
            _ => {}
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        match capability {
            Capability::Pointer => {
                if let Some(p) = self.pointer.take() {
                    p.release();
                }
            }
            Capability::Touch => {
                if let Some(t) = self.touch.take() {
                    t.release();
                }
            }
            _ => {}
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for e in events {
            if !self.is_ours(&e.surface) {
                continue;
            }
            let (x, y) = e.position;
            match e.kind {
                PointerEventKind::Press { button, .. } if button == BTN_LEFT => {
                    self.input_down(MOUSE, x, y)
                }
                PointerEventKind::Release { button, .. } if button == BTN_LEFT => {
                    self.input_up(MOUSE)
                }
                PointerEventKind::Leave { .. } => self.input_cancel(MOUSE),
                _ => {}
            }
        }
    }
}

impl TouchHandler for App {
    fn down(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        _: u32,
        surface: wl_surface::WlSurface,
        id: i32,
        position: (f64, f64),
    ) {
        if self.is_ours(&surface) {
            self.input_down(id, position.0, position.1);
        }
    }
    fn up(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        _: u32,
        id: i32,
    ) {
        self.input_up(id);
    }
    fn motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: u32,
        _: i32,
        _: (f64, f64),
    ) {
    }
    fn shape(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: i32,
        _: f64,
        _: f64,
    ) {
    }
    fn orientation(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_touch::WlTouch,
        _: i32,
        _: f64,
    ) {
    }
    fn cancel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_touch::WlTouch) {
        self.repeat = None;
        self.ui.reset();
        self.draw();
    }
}

delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_layer!(App);
delegate_seat!(App);
delegate_pointer!(App);
delegate_touch!(App);
delegate_registry!(App);
