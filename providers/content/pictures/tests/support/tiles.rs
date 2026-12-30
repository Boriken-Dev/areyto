//! A stand-in for the decoder a node lends.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::time::Duration;

use areyto_api::guatiao::Map;
use areyto_api::guatiao::library::{Object, ProviderError};
use cibucan::model::{Edge, Input, Limit, Output};
use cibucan::unit::{Batch, flags, unit_of_vec};
use cibucan::{Edges, Flow, Open, Run, Signal, Step, Unit, into_run, moved};
use cibucan_media::forms::{PACKETS, PICTURE, PacketDescription, PictureDescription, layout};

/// What the stand-in does besides decoding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Fault {
    #[default]
    None,
    /// It gives all but the last of four tiles.
    Loses,
    /// It gives each two tiles in each other's place.
    Swaps,
    /// Its tiles are larger than the file says.
    Larger,
    /// It has no place now.
    Busy,
}

/// A decoder of tiles that say a colour each, in place of a picture of it.
#[derive(Debug, Clone, Default)]
pub struct Tiles {
    /// Whether it gives light alone.
    pub grey: bool,
    pub fault: Fault,
    /// How many it decoded, over all its runs.
    pub decoded: Arc<AtomicUsize>,
    /// How long each run takes before it gives anything.
    pub rest: Duration,
    /// How many runs are open, and the most there were at once.
    pub open: Arc<AtomicUsize>,
    pub most: Arc<AtomicUsize>,
}

impl Step for Tiles {
    fn edges(&self) -> Result<Edges, ProviderError> {
        let edge = |name: &str, on: Option<&str>| Edge {
            name: name.to_string(),
            takes: vec![Input::of(PACKETS).accepting(Limit::exactly("medium", "picture"))],
            gives: vec![Output {
                on: on.map(str::to_string),
                ..Output::of(PICTURE)
            }],
            ..Edge::default()
        };
        Ok(Edges {
            step: "test tiles".to_string(),
            edges: vec![edge("decode.card", Some("card")), edge("decode", None)],
            why: None,
        })
    }

    fn open(&self, open: Open, _: Object<dyn Signal>) -> Result<Object<dyn Run>, ProviderError> {
        if self.fault == Fault::Busy {
            return Err(areyto_api::error::busy_for(3, "no place"));
        }
        let packets = PacketDescription::of(&open.inputs[0].description).expect("packets");
        assert_eq!(
            (open.edges[0].as_str(), packets.codec.as_str()),
            ("decode", "hevc")
        );
        if packets.length_size != Some(4) {
            return Err(areyto_api::error::bad_value("lengths of another size"));
        }
        let more = if self.fault == Fault::Larger { 2 } else { 0 };
        let open = self.open.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(open, Ordering::SeqCst);
        Ok(into_run(Decoding {
            said: PictureDescription {
                width: packets.width.expect("a width") + more,
                height: packets.height.expect("a height"),
                layout: if self.grey {
                    layout::LUMA8
                } else {
                    layout::RGB8
                }
                .to_string(),
                ..PictureDescription::default()
            },
            fault: self.fault,
            decoded: Arc::clone(&self.decoded),
            rest: self.rest,
            open: Arc::clone(&self.open),
            waiting: VecDeque::new(),
            told: false,
            ended: false,
        }))
    }
}

struct Decoding {
    said: PictureDescription,
    fault: Fault,
    decoded: Arc<AtomicUsize>,
    rest: Duration,
    open: Arc<AtomicUsize>,
    waiting: VecDeque<(i64, [u8; 3])>,
    told: bool,
    ended: bool,
}

impl Drop for Decoding {
    fn drop(&mut self) {
        self.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Decoding {
    fn picture(&self, colour: [u8; 3]) -> Unit {
        let pixels = self.said.width as usize * self.said.height as usize;
        let sample = if self.said.layout == layout::LUMA8 {
            &colour[..1]
        } else {
            &colour[..]
        };
        let mut unit = unit_of_vec(sample.repeat(pixels));
        unit.set_flags(flags::BEGINS);
        unit
    }
}

impl Flow for Decoding {
    fn poll(&mut self) -> u32 {
        0
    }

    fn offer(&mut self, _: u32, units: &mut Batch<'_>) -> Result<u64, ProviderError> {
        let mut taken = 0;
        for at in 0..units.capacity() {
            let Some(unit) = units.take(at) else { break };
            let bytes = unit.bytes(0).unwrap_or_default();
            let [0, 0, 0, 3, r, g, b] = *bytes else {
                return Err(areyto_api::error::bad_value("no tile of the tests"));
            };
            self.waiting.push_back((unit.start(), [r, g, b]));
            self.decoded.fetch_add(1, Ordering::Relaxed);
            taken += 1;
        }
        Ok(taken)
    }

    fn pull(&mut self, _: u32, units: &mut Batch<'_>) -> Result<u64, ProviderError> {
        let mut answer = 0;
        if !self.told && !self.waiting.is_empty() {
            self.told = true;
            std::thread::sleep(self.rest);
            answer |= moved::CHANGED;
        }
        let mut given = 0;
        while given < units.capacity() {
            let Some((at, colour)) = self.waiting.pop_front() else {
                break;
            };
            if self.fault == Fault::Loses && at == 3 {
                continue;
            }
            let mut unit = self.picture(colour);
            unit.set_place(
                if self.fault == Fault::Swaps {
                    at ^ 1
                } else {
                    at
                },
                1,
            );
            if units.put(unit).is_err() {
                break;
            }
            given += 1;
        }
        answer |= given as u64;
        if self.ended && self.waiting.is_empty() {
            answer |= moved::ENDED;
        }
        Ok(answer)
    }

    fn end(&mut self, _: u32) -> Result<(), ProviderError> {
        self.ended = true;
        Ok(())
    }

    fn outputs(&mut self) -> u32 {
        1
    }

    fn describe(&mut self, _: u32) -> Result<Map, ProviderError> {
        Ok(self.said.to_map())
    }
}
