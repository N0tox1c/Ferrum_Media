#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plane {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u16>,
}

impl Plane {
    pub(crate) fn zeroed(width: u32, height: u32) -> Self {
        Plane {
            width,
            height,
            data: vec![0u16; (width as usize) * (height as usize)],
        }
    }

    #[inline]
    pub fn get(&self, x: u32, y: u32) -> u16 {
        self.data[(y as usize) * (self.width as usize) + (x as usize)]
    }

    #[inline]
    pub(crate) fn set(&mut self, x: u32, y: u32, value: u16) {
        self.data[(y as usize) * (self.width as usize) + (x as usize)] = value;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub keyframe: bool,
    pub width: u32,
    pub height: u32,
    pub sample_aspect_ratio: (u32, u32),
    pub planes: Vec<Plane>,
}
