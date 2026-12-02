use super::*;

impl App {
    pub(super) fn show_surface(&mut self) {
        if self.surf.is_some() {
            return;
        }
        self.cfg = Config::load();
        self.theme = Theme::load(self.cfg.osk_opacity as f32 / 100.0);
        if let Ok(ui) = build_ui(&self.cfg) {
            self.ui = ui;
        }
        self.teardown_at = None;

        // Output left to the compositor: the one of the focused app. The provisional geometry is the first output's, corrected on `surface_enter` if the real output differs.
        let (ow, oh, scale) = self.output_geometry(None);
        let height = keyboard_height(ow, oh, self.cfg.osk_height);
        let surface = self.compositor.create_surface(&self.qh);
        let layer = self.layer_shell.create_layer_surface(
            &self.qh,
            surface,
            Layer::Overlay,
            Some("pop-osk"),
            None,
        );
        layer.set_anchor(Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_size(0, height);
        layer.set_exclusive_zone(height as i32);
        // Never keyboard focus: the target app keeps its text field.
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.wl_surface().set_buffer_scale(scale);
        layer.commit();

        self.ui.set_size(ow as f32, height as f32);
        let page = if self.im_active {
            layout::page_for_purpose(self.purpose)
        } else {
            Page::Letters
        };
        self.ui.set_page(page);
        self.ui.im_active = self.im_active && self.im.is_some();
        self.apply_autocap();
        self.surf = Some(Surf {
            layer,
            w: ow as u32,
            h: height,
            scale,
            configured: false,
            output: None,
        });
        self.visible.store(true, Ordering::SeqCst);
        self.send_keymap();
    }

    pub(super) fn resize_surface(&mut self) {
        let Some(s) = self.surf.as_ref() else {
            return;
        };
        let (ow, oh, scale) = self.output_geometry(s.output.as_ref());
        let height = keyboard_height(ow, oh, self.cfg.osk_height);
        if s.scale != scale {
            s.layer.wl_surface().set_buffer_scale(scale);
        }
        if s.h != height {
            s.layer.set_size(0, height);
            s.layer.set_exclusive_zone(height as i32);
            s.layer.commit();
        }
    }

    pub(super) fn hide_surface(&mut self) {
        self.repeat = None;
        if self.surf.take().is_some() {
            self.ui.reset();
            self.pool = None;
            self.pixmap = None;
            self.drawn = None;
            self.teardown_at = Some(Instant::now() + TEARDOWN_DELAY);
        }
        self.visible.store(false, Ordering::SeqCst);
    }

    pub(super) fn draw(&mut self) {
        let t = debug().then(Instant::now);
        self.draw_inner();
        if let Some(t) = t {
            eprintln!("[pop-osk] dessin : {:?}", t.elapsed());
        }
    }

    pub(super) fn draw_inner(&mut self) {
        let Some(surf) = self.surf.as_ref() else {
            return;
        };
        if !surf.configured {
            return;
        }
        let (w, h, scale) = (surf.w.max(1), surf.h.max(1), surf.scale.max(1));
        let (pw, ph) = (w * scale as u32, h * scale as u32);
        self.ui.set_size(w as f32, h as f32);
        let views = self.ui.views();

        if self
            .pixmap
            .as_ref()
            .is_none_or(|p| p.width() != pw || p.height() != ph)
        {
            self.pixmap = render::new_pixmap(pw, ph);
            self.drawn = None;
        }
        let Some(pm) = self.pixmap.as_mut() else {
            return;
        };
        let painter = self.painter.get_or_insert_with(Painter::new);

        // Same layout as the last frame: only keys whose state changes (press, modifier) are redrawn.
        let changed: Option<Vec<usize>> = self
            .drawn
            .as_ref()
            .filter(|d| d.size == (pw, ph) && d.scale == scale && d.views.len() == views.len())
            .filter(|d| {
                d.views.iter().zip(&views).all(|(a, b)| {
                    a.rect == b.rect && a.label == b.label && a.hint == b.hint && a.look == b.look
                })
            })
            .map(|d| {
                d.views
                    .iter()
                    .zip(&views)
                    .enumerate()
                    .filter(|(_, (a, b))| a != b)
                    .map(|(i, _)| i)
                    .collect()
            });
        let dirty = match changed {
            Some(c) if c.is_empty() => return,
            Some(c) => render::redraw_keys(pm, painter, &self.theme, &views, &c, scale as f32),
            None => {
                render::draw(pm, painter, &self.theme, &views, scale as f32);
                Some((0, 0, pw as i32, ph as i32))
            }
        };
        self.drawn = Some(Drawn {
            size: (pw, ph),
            scale,
            views,
        });
        let Some((dx, dy, dw, dh)) = dirty else {
            return;
        };

        let need = pw as usize * ph as usize * 4;
        if self.pool.is_none() {
            self.pool = SlotPool::new(need.max(4096), &self.shm).ok();
        }
        let Some(pool) = self.pool.as_mut() else {
            return;
        };
        let Ok((buffer, canvas)) =
            pool.create_buffer(pw as i32, ph as i32, pw as i32 * 4, self.shm_format)
        else {
            return;
        };
        let src = pm.data();
        let n = need.min(canvas.len()).min(src.len());
        if self.swap_rb {
            let (dst, _) = canvas[..n].as_chunks_mut::<4>();
            let (srcp, _) = src[..n].as_chunks::<4>();
            for (d, s) in dst.iter_mut().zip(srcp) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = s[3];
            }
        } else {
            canvas[..n].copy_from_slice(&src[..n]);
        }
        let Some(surf) = self.surf.as_ref() else {
            return;
        };
        let wl = surf.layer.wl_surface();
        wl.damage_buffer(dx, dy, dw, dh);
        if buffer.attach_to(wl).is_ok() {
            surf.layer.commit();
        }
    }
}
