use super::*;
use std::sync::Arc;

type Session = Arc<Mutex<BrowserManager>>;
#[derive(Default)]
pub struct BrowserPool {
    sessions: std::sync::Mutex<Vec<(String, String, Session)>>,
}

impl BrowserPool {
    pub fn existing(&self, scope: &str, thread: &str) -> Res<Option<Session>> {
        let all = self
            .sessions
            .lock()
            .map_err(|_| "Browser pool unavailable")?;
        Ok(all
            .iter()
            .find(|(s, t, _)| s == scope && t == thread)
            .map(|(_, _, b)| b.clone()))
    }

    // Each conversation has an isolated, short-lived browser profile.
    pub fn session(&self, scope: &str, thread: &str) -> Res<Session> {
        let mut all = self
            .sessions
            .lock()
            .map_err(|_| "Browser pool unavailable")?;
        let entry = if let Some(i) = all.iter().position(|(s, t, _)| s == scope && t == thread) {
            all.remove(i)
        } else {
            if all.len() >= 4 {
                let idle = |session: &Session| {
                    Arc::strong_count(session) == 1 && session.try_lock().is_ok_and(|b| !b.manual)
                };
                let i = all
                    .iter()
                    .position(|(_, _, b)| {
                        idle(b)
                            && b.try_lock()
                                .is_ok_and(|m| m.inner.try_lock().is_ok_and(|v| v.is_none()))
                    })
                    .or_else(|| all.iter().position(|(_, _, b)| idle(b)))
                    .ok_or("Close a browser session first.")?;
                all.remove(i);
            }
            (scope.to_owned(), thread.to_owned(), Session::default())
        };
        let session = entry.2.clone();
        all.push(entry);
        Ok(session)
    }
}

impl BrowserManager {
    pub async fn elements(&self) -> Res<Value> {
        let mut guard = self.inner.lock().await;
        let live = guard.as_mut().ok_or("Open a live page first.")?;
        Self::eval_snapshot(live).await
    }

    // Live frames never enter chat history or the artifact store.
    pub async fn frame(&self) -> Res<Value> {
        let mut guard = self.inner.lock().await;
        if let Some(live) = guard.as_mut() {
            let meta=live.ws.call("Runtime.evaluate",json!({"expression":"({url:location.href,title:document.title,innerWidth,innerHeight,scrollY})","returnByValue":true})).await?;
            let mut page = meta["result"]["value"].clone();
            if !page.is_object() {
                return Err("Page is loading".into());
            }
            let shot=live.ws.call("Page.captureScreenshot",json!({"format":"jpeg","quality":78,"captureBeyondViewport":false,"optimizeForSpeed":true})).await?;
            page["screenshotDataUrl"] =
                json!(format!("data:image/jpeg;base64,{}", field(&shot, "data")));
            page["engine"] = json!("cdp");
            page["manual"] = json!(self.manual);
            return Ok(page);
        }
        if let Some(f) = self.fallback.lock().await.as_ref() {
            return Ok(
                json!({"engine":"html_fallback","url":f.url,"title":f.title,"elements":f.elements,"text":f.text,"manual":self.manual}),
            );
        }
        Ok(json!({"closed":true,"manual":self.manual}))
    }

    pub async fn input(&self, req: &Value) -> Res<Value> {
        let mut guard = self.inner.lock().await;
        let live = guard.as_mut().ok_or("Open a live page first.")?;
        let ws = &mut live.ws;
        let x = req["x"].as_f64().unwrap_or_default().clamp(0., 4096.);
        let y = req["y"].as_f64().unwrap_or_default().clamp(0., 4096.);
        match field(req, "kind") {
            "wheel" => {
                let delta = req["delta"]
                    .as_f64()
                    .unwrap_or_default()
                    .clamp(-2000., 2000.);
                ws.call(
                    "Input.dispatchMouseEvent",
                    json!({"type":"mouseWheel","x":x,"y":y,"deltaY":delta,"deltaX":0}),
                )
                .await?;
            }
            "move" | "down" | "up" => {
                let kind = field(req, "kind");
                let event = match kind {
                    "down" => "mousePressed",
                    "up" => "mouseReleased",
                    _ => "mouseMoved",
                };
                let pressed = kind == "down" || (kind == "move" && req["drag"] == true);
                ws.call("Input.dispatchMouseEvent",json!({"type":event,"x":x,"y":y,"button":if pressed || kind=="up" {"left"} else {"none"},"buttons":u8::from(pressed),"clickCount":if kind=="move"{0}else{1}})).await?;
            }
            "text" => {
                let text = field(req, "text");
                if text.len() > 32768 {
                    return Err("Text too long".into());
                }
                ws.call("Input.insertText", json!({"text":text})).await?;
            }
            "key" => {
                let key = field(req, "key");
                let code = match key {
                    "Enter" => 13,
                    "Tab" => 9,
                    "Backspace" => 8,
                    "Delete" => 46,
                    "Escape" => 27,
                    "ArrowLeft" => 37,
                    "ArrowUp" => 38,
                    "ArrowRight" => 39,
                    "ArrowDown" => 40,
                    "Home" => 36,
                    "End" => 35,
                    "PageUp" => 33,
                    "PageDown" => 34,
                    "a" => 65,
                    _ => return Err("Unsupported browser key".into()),
                };
                for event in ["keyDown", "keyUp"] {
                    ws.call("Input.dispatchKeyEvent",json!({"type":event,"key":key,"windowsVirtualKeyCode":code,"modifiers":if key=="a"{2}else if req["shift"]==true{8}else{0},"text":if key=="Enter" && event=="keyDown"{"\r"}else{""}})).await?;
                }
            }
            "forward" => {
                let h = ws.call("Page.getNavigationHistory", json!({})).await?;
                let i = h["currentIndex"].as_u64().unwrap_or_default() as usize;
                let id = h["entries"][i + 1]["id"].as_i64().ok_or("No next page")?;
                ws.call("Page.navigateToHistoryEntry", json!({"entryId":id}))
                    .await?;
            }
            "size" => {
                let width = req["width"].as_u64().unwrap_or(1280).clamp(320, 1920);
                let height = req["height"].as_u64().unwrap_or(800).clamp(320, 1440);
                ws.call(
                    "Emulation.setDeviceMetricsOverride",
                    json!({"width":width,"height":height,"deviceScaleFactor":1,"mobile":false}),
                )
                .await?;
            }
            _ => return Err("Unsupported browser input".into()),
        }
        Ok(json!({"ok":true}))
    }
}

#[test]
fn sessions_follow_scope_and_thread() {
    let pool = BrowserPool::default();
    let a = pool.session("a", "1").unwrap();
    assert!(Arc::ptr_eq(&a, &pool.session("a", "1").unwrap()));
    assert!(!Arc::ptr_eq(&a, &pool.session("b", "1").unwrap()));
    assert!(!Arc::ptr_eq(&a, &pool.session("a", "2").unwrap()));
    for i in 0..8 {
        pool.session("b", &i.to_string()).unwrap();
    }
    assert!(Arc::ptr_eq(&a, &pool.session("a", "1").unwrap()));
}
