use super::opus_codec::FRAME_SAMPLES;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_FRAMES: usize = 5;
const MAX_AGE: Duration = Duration::from_millis(100);

#[derive(Default)]
struct Frames(VecDeque<(Instant, Vec<i16>)>);

impl Frames {
    fn push(&mut self, frame: Vec<i16>) {
        if self.0.len() == MAX_FRAMES {
            self.0.pop_front();
        }
        self.0.push_back((Instant::now(), frame));
    }

    fn take(&mut self) -> Option<Vec<i16>> {
        while let Some((received, frame)) = self.0.pop_front() {
            if received.elapsed() < MAX_AGE {
                return Some(frame);
            }
        }
        None
    }
}

#[derive(Default)]
pub(crate) struct RoomAudio {
    state: Mutex<Routes>,
    pub agent_playing: Arc<AtomicBool>,
}

#[derive(Default)]
struct Routes {
    send_agent: bool,
    receive_room: bool,
    agent: Frames,
    room: Frames,
    partial: Vec<i16>,
    room_playing: Option<Arc<AtomicBool>>,
}

impl RoomAudio {
    pub fn new(agent_playing: Arc<AtomicBool>) -> Self {
        Self {
            agent_playing,
            ..Self::default()
        }
    }

    pub fn set_routes(&self, send_agent: bool, receive_room: bool) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.send_agent = send_agent;
        state.receive_room = receive_room;
        if !send_agent {
            state.agent.0.clear();
            state.partial.clear();
        }
        if !receive_room {
            state.room.0.clear();
        }
    }

    pub fn set_room_playback(&self, playing: Option<Arc<AtomicBool>>) {
        if let Ok(mut state) = self.state.lock() {
            state.room_playing = playing;
        }
    }

    pub fn room_playing(&self) -> bool {
        self.state.lock().is_ok_and(|state| {
            state
                .room_playing
                .as_ref()
                .is_some_and(|gate| gate.load(Ordering::Acquire))
        })
    }

    pub fn publish_agent(&self, pcm: &[i16]) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if !state.send_agent {
            return;
        }
        let mut pcm = pcm;
        while !pcm.is_empty() {
            let count = pcm.len().min(FRAME_SAMPLES - state.partial.len());
            state.partial.extend_from_slice(&pcm[..count]);
            pcm = &pcm[count..];
            if state.partial.len() == FRAME_SAMPLES {
                let frame = std::mem::take(&mut state.partial);
                state.agent.push(frame);
            }
        }
    }

    pub fn publish_room(&self, frame: Vec<i16>) {
        if let Ok(mut state) = self.state.lock()
            && state.receive_room
        {
            state.room.push(frame);
        }
    }

    pub fn clear_room_input(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.room.0.clear();
        }
    }

    pub fn agent_frame(&self) -> Option<Vec<i16>> {
        self.state.lock().ok()?.agent.take()
    }

    pub fn room_frame(&self) -> Option<Vec<i16>> {
        self.state.lock().ok()?.room.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_routes_start_private_and_drop_samples_when_disabled() {
        let route = RoomAudio::default();
        let frame = vec![42; FRAME_SAMPLES];
        route.publish_agent(&frame);
        route.publish_room(frame.clone());
        assert!(route.agent_frame().is_none());
        assert!(route.room_frame().is_none());

        route.set_routes(true, true);
        route.publish_agent(&frame[..FRAME_SAMPLES / 2]);
        route.publish_agent(&frame[FRAME_SAMPLES / 2..]);
        route.publish_room(frame.clone());
        assert_eq!(route.agent_frame(), Some(frame.clone()));
        assert_eq!(route.room_frame(), Some(frame.clone()));

        route.publish_agent(&frame);
        route.publish_room(frame);
        route.set_routes(false, false);
        route.set_routes(true, true);
        assert!(route.agent_frame().is_none());
        assert!(route.room_frame().is_none());
    }
}
