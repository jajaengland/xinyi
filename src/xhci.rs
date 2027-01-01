//! Polled xHCI root-port enumeration. Boot firmware USB stays in its own path.
#[path = "xhci_ownership.rs"]
mod ownership;

use crate::{hardware_model::Device, interrupts::timer_ticks, loader::Frames, pci};
use core::{arch::asm, fmt, fmt::Write, ptr, sync::atomic::{compiler_fence, Ordering}};

type Result<T> = core::result::Result<T, &'static str>;
const WINDOW: u32 = 0x1_0000;
const PAGE: u32 = 4096;
const SECTOR: usize = 512;
const PORT_POWER: u32 = 1 << 9;
const PORT_ENABLED: u32 = 1 << 1;
const PORT_CONNECTED: u32 = 1;
const CONNECT_CHANGED: u32 = 1 << 17;
const PORT_RW_STICKY: u32 = PORT_POWER | (3 << 14) | (7 << 25);
const MAX_PROBE_PORTS: usize = 32;
const CONTROLLER_PAGES: u32 = 6;
const SLOT_PAGES: u32 = 4;

#[derive(Clone, Copy)]
enum SlotPage {
    OutputContext,
    ControlRing,
    BulkOutRing,
    BulkInRing,
}

fn word(address: u32) -> u32 {
    unsafe { ptr::read_volatile(address as *const u32) }
}
fn put(address: u32, value: u32) {
    unsafe { ptr::write_volatile(address as *mut u32, value) }
}
fn pair(address: u32, value: u32) {
    put(address, value);
    put(address + 4, 0);
}
fn wait(mut ready: impl FnMut() -> bool) -> bool {
    let start = timer_ticks();
    loop {
        if ready() { return true; }
        if timer_ticks().wrapping_sub(start) >= 100 { return false; }
        unsafe { asm!("hlt", options(nomem, nostack)); }
    }
}

struct Registers {
    op: u32,
    door: u32,
    event: u32,
    ports: u32,
    slots: u32,
    context: u32,
    scratch: u32,
    legacy: Option<u32>,
    port_power_control: bool,
}
impl Registers {
    fn open(device: Device) -> Result<Self> {
        let read = |offset| pci::read(device.bus, device.slot, device.function, offset);
        let bar = read(0x10);
        let base = bar & !15;
        if read(0x0c) >> 16 & 0x7f != 0 || bar & 1 != 0
            || !matches!(bar & 6, 0 | 4) || (bar & 6 == 4 && read(0x14) != 0)
            || base < 0x8000_0000 || base.checked_add(WINDOW).is_none()
            || read(4) & 2 == 0 || crate::multiboot::mmap_range().is_none()
        {
            return Err("unsupported PCI register window");
        }
        let mut overlaps_ram = false;
        crate::multiboot::for_each_region(|r| {
            overlaps_ram |= r.kind == 1 && r.base < u64::from(base + WINDOW)
                && r.base.saturating_add(r.length) > u64::from(base);
        });
        if overlaps_ram { return Err("register window overlaps RAM"); }

        let cap = word(base);
        let op = cap & 0xff;
        let params = word(base + 4);
        let ports = params >> 24;
        let slots = params & 255;
        let hcc = word(base + 0x10);
        let door = word(base + 0x14) & !3;
        let runtime = word(base + 0x18) & !31;
        if !(0x100..0x200).contains(&(cap >> 16)) || op < 0x20 || op & 3 != 0
            || ports == 0 || slots == 0 || door < op + 0x400 + ports * 16
            || door > WINDOW - 1024 || runtime < 0x20 || runtime > WINDOW - 64
        {
            return Err("unsupported controller capabilities");
        }
        let p2 = word(base + 8);
        let scratch = ((p2 >> 16) & 0x3e0) | ((p2 >> 27) & 31);
        if scratch > 64 || word(base + op + 8) & 1 == 0 { return Err("unsupported scratchpad or page size"); }
        let mut ext = (hcc >> 16) * 4;
        let mut legacy = None;
        for _ in 0..64 {
            if ext == 0 {
                return Ok(Self { op: base+op, door: base+door, event: base+runtime+32,
                    ports, slots: slots.min(8), context: if hcc & 4 != 0 {64} else {32}, scratch, legacy, port_power_control: hcc & 8 != 0 });
            }
            if !(0x20..=WINDOW-4).contains(&ext) { break; }
            let value = word(base+ext);
            if value & 255 == 1 {
                if ext > WINDOW-8 || legacy.is_some() { break; }
                legacy = Some(base+ext);
            }
            let next = (value >> 8 & 255) * 4;
            ext = if next == 0 {0} else { ext + next };
        }
        Err("invalid extended capabilities")
    }

    fn claim(&self, log: &mut impl Write) -> Result<()> {
        let Some(legacy) = self.legacy else {
            let _ = writeln!(log, "xHCI has no firmware ownership capability.");
            return Ok(());
        };
        let claimed = ownership::claim(
            || word(legacy),
            |request| unsafe {
                // The OS byte can change without writing the firmware semaphore.
                let semaphore = (legacy + 3) as *mut u8;
                let bits = ptr::read_volatile(semaphore);
                ptr::write_volatile(semaphore, (bits & !1) | u8::from(request));
            },
            |released| wait(released),
        );
        if !claimed { return Err("firmware did not release the USB controller after handoff request"); }
        let control = legacy + 4;
        put(control, ownership::disable_legacy_smis(word(control)));
        let _ = writeln!(log, "xHCI firmware ownership released.");
        Ok(())
    }

    fn stop(&self) -> bool {
        put(self.op, 0);
        wait(|| word(self.op + 4) & 1 != 0)
    }

    fn port_register(&self, port: u32) -> u32 {
        self.op + 0x400 + (port - 1) * 16
    }

    fn read_ports(&self, states: &mut [u32]) {
        for (index, state) in states.iter_mut().enumerate() {
            *state = word(self.port_register(index as u32 + 1));
        }
    }
}

fn connected_ports(states: &[u32]) -> usize {
    states.iter().filter(|&&state| state & PORT_CONNECTED != 0).count()
}

fn report_port_states(log: &mut impl Write, label: &str, states: &[u32]) {
    let _ = writeln!(log, "{} PORTSC:", label);
    for (group, ports) in states.chunks(6).enumerate() {
        let _ = write!(log, "  {:2}:", group * 6 + 1);
        for state in ports {
            let _ = write!(log, " {:08x}", state);
        }
        let _ = writeln!(log);
    }
}

struct Session { regs: Registers, dma: Frames, command: u32, command_cycle: u32, dequeue: u32, cycle: u32 }

impl Session {
    fn page(&self, number: u32) -> u32 { self.dma.base() + number * PAGE }
    fn slot_page(&self, slot: u32, page: SlotPage) -> u32 {
        self.page(CONTROLLER_PAGES + self.regs.scratch + (slot - 1) * SLOT_PAGES + page as u32)
    }

    fn trb(address: u32, parameter: u32, upper: u32, status: u32, control: u32) {
        put(address, parameter);
        put(address+4, upper);
        put(address+8, status);
        compiler_fence(Ordering::Release);
        put(address+12, control);
    }

    fn initialize(&self) {
        for index in 0..self.regs.scratch {
            pair(self.page(5) + index * 8, self.page(CONTROLLER_PAGES + index));
        }
        if self.regs.scratch != 0 { pair(self.page(0), self.page(5)); }
        let erst = self.page(0)+2048;
        pair(erst, self.page(2));
        put(erst+8, 256);
        put(self.regs.op+0x38, self.regs.slots);
        pair(self.regs.op+0x30, self.page(0));
        pair(self.regs.op+0x18, self.page(1)|1);
        put(self.regs.event+8, 1);
        pair(self.regs.event+0x18, self.page(2));
        pair(self.regs.event+0x10, erst);
        put(self.regs.op, 1);
    }

    fn event(&mut self, kind: u32, expected: u32, port: Option<u32>) -> Result<(u32, u32)> {
        for _ in 0..256 {
            let address = self.page(2)+self.dequeue*16;
            if !wait(|| word(address+12) & 1 == self.cycle || word(self.regs.op+4) & 4 != 0
                || port.is_some_and(|port| !self.port_ready(port))) {
                return Err("event timeout");
            }
            if word(self.regs.op+4) & 4 != 0 { return Err("host controller error"); }
            if port.is_some_and(|port| !self.port_ready(port)) { return Err("USB link changed during transfer"); }
            compiler_fence(Ordering::Acquire);
            let (param, status, flags) = (word(address), word(address+8), word(address+12));
            self.dequeue += 1;
            if self.dequeue == 256 { self.dequeue = 0; self.cycle ^= 1; }
            pair(self.regs.event+0x18, self.page(2)+self.dequeue*16 | 8);
            if (flags >> 10) & 63 == kind {
                let code = status >> 24;
                if code != 1 && !(kind == 32 && code == 13) { return Err("controller rejected a USB request"); }
                if param != expected { return Err("unexpected event pointer"); }
                return Ok((status, flags));
            }
        }
        Err("too many unmatched events")
    }

    fn command(&mut self, kind: u32, slot: u32, parameter: u32) -> Result<u32> {
        let address = self.page(1) + self.command * 16;
        let cycle = self.command_cycle;
        if self.command == 254 {
            Self::trb(address + 16, self.page(1), 0, 0, (6<<10) | (1<<1) | cycle);
            self.command = 0;
            self.command_cycle ^= 1;
        } else {
            self.command += 1;
        }
        Self::trb(address, parameter, 0, 0, (slot << 24) | (kind << 10) | cycle);
        put(self.regs.door, 0);
        self.event(33, address, None).map(|(_, flags)| flags >> 24)
    }

    fn disable_slot(&mut self, slot: u32) -> Result<()> {
        self.command(10, slot, 0)?;
        pair(self.page(0) + 8 * slot, 0);
        Ok(())
    }

    fn descriptor(&mut self, port: u32, speed: u32, slot: u32, cursor: &mut u32) -> Result<[u8; 18]> {
        let output = self.slot_page(slot, SlotPage::OutputContext);
        let control = self.slot_page(slot, SlotPage::ControlRing);
        let input = self.page(3);
        for address in [output, control, input] {
            unsafe { ptr::write_bytes(address as *mut u8, 0, PAGE as usize); }
        }
        let size = self.regs.context;
        let ep = input + 2 * size;
        let max_packet = match speed { 1 | 2 => 8, 3 => 64, 4 | 5 => 512, _ => return Err("unsupported port speed") };
        pair(self.page(0)+8*slot, output);
        put(input+4, 3); // Add slot context and endpoint zero context.
        put(input+size, (speed << 20) | (1 << 27));
        put(input+size+4, port << 16);
        put(ep+4, (max_packet << 16) | (4 << 3) | (3 << 1));
        pair(ep+8, control|1);
        put(ep+16, 8);
        self.command(11, slot, input)?;

        if speed == 1 {
            self.control(slot, cursor, [0x80, 6, 0, 1, 0, 0, 8, 0])?;
            let packet = word(self.page(4)+4) >> 24;
            if !matches!(packet, 8 | 16 | 32 | 64) { return Err("invalid full-speed control packet size"); }
            if packet != 8 {
                // Keep the current endpoint-zero dequeue state when updating MPS.
                unsafe { ptr::write_bytes(input as *mut u8, 0, PAGE as usize); }
                put(input+4, 2);
                put(ep+4, packet << 16);
                self.command(13, slot, input)?;
            }
        }
        self.control(slot, cursor, [0x80, 6, 0, 1, 0, 0, 18, 0])?;
        let mut descriptor = [0; 18];
        unsafe { ptr::copy_nonoverlapping(self.page(4) as *const u8, descriptor.as_mut_ptr(), 18); }
        if descriptor[0] != 18 || descriptor[1] != 1 { return Err("invalid device descriptor"); }
        Ok(descriptor)
    }

    fn control(&mut self, slot: u32, cursor: &mut u32, setup: [u8; 8]) -> Result<()> {
        if *cursor > 252 { return Err("control ring full"); }
        let ring = self.slot_page(slot, SlotPage::ControlRing) + *cursor * 16;
        let length = u32::from(u16::from_le_bytes([setup[6], setup[7]]));
        let input = setup[0] & 128 != 0;
        if length > PAGE || (length != 0 && !input) { return Err("unsupported control request"); }
        let trt = if length != 0 { 3 << 16 } else { 0 };
        Self::trb(ring, u32::from_le_bytes(setup[..4].try_into().unwrap()),
            u32::from_le_bytes(setup[4..].try_into().unwrap()), 8, (2<<10) | (1<<6) | trt | 1);
        if length != 0 {
            Self::trb(ring+16, self.page(4), 0, length, (3<<10) | (1<<16) | 1);
        }
        let trbs = if length != 0 {3} else {2};
        let status = ring + (trbs - 1) * 16;
        *cursor += trbs;
        Self::trb(status, 0, 0, 0, (4<<10) | (1<<5) | (u32::from(!input)<<16) | 1);
        put(self.regs.door+slot*4, 1);
        self.event(32, status, None)?;
        Ok(())
    }

    fn storage(&mut self, port: u32, slot: u32, speed: u32, cursor: &mut u32, descriptor: &[u8; 18]) -> Result<(Storage, u32)> {
        if speed == 2 { return Err("low-speed USB devices do not support bulk storage"); }
        if descriptor[4] == 9 { return Err("USB hub detected; downstream devices are not probed yet"); }
        let mut endpoints = None;
        for number in 0..descriptor[17].min(4) {
            self.control(slot, cursor, [0x80, 6, number, 2, 0, 0, 9, 0])?;
            let length = word(self.page(4)) >> 16;
            if !(9..=1024).contains(&length) { return Err("unsupported configuration descriptor size"); }
            self.control(slot, cursor, [0x80, 6, number, 2, 0, 0, length as u8, (length>>8) as u8])?;
            let data = unsafe { core::slice::from_raw_parts(self.page(4) as *const u8, length as usize) };
            endpoints = bulk_configuration(data, speed)?;
            if endpoints.is_some() { break; }
        }
        let Some((config, mut out, mut input)) = endpoints else {
            return Err("no compatible SCSI Bulk-Only storage interface (08/06/50)");
        };
        let context = self.page(3);
        let size = self.regs.context;
        unsafe {
            ptr::write_bytes(context as *mut u8, 0, PAGE as usize);
            let output = self.slot_page(slot, SlotPage::OutputContext);
            ptr::copy_nonoverlapping(output as *const u8, (context+size) as *mut u8, size as usize);
        }
        let entries = out.dci.max(input.dci);
        put(context+size, (word(context+size) & !(31<<27)) | (entries<<27));
        put(context+size+12, 0);
        put(context+4, 1 | (1<<out.dci) | (1<<input.dci));
        out.ring = self.slot_page(slot, SlotPage::BulkOutRing);
        input.ring = self.slot_page(slot, SlotPage::BulkInRing);
        for endpoint in [&out, &input] {
            unsafe { ptr::write_bytes(endpoint.ring as *mut u8, 0, PAGE as usize); }
            let ep = context + (endpoint.dci + 1)*size;
            let kind = if endpoint.dci & 1 != 0 {6} else {2};
            put(ep+4, (endpoint.packet<<16) | (endpoint.burst<<8) | (kind<<3) | (3<<1));
            pair(ep+8, endpoint.ring|1);
            put(ep+16, endpoint.packet);
        }
        self.command(12, slot, context)?;
        self.control(slot, cursor, [0, 9, config, 0, 0, 0, 0, 0])?;
        let mut capacity = [0; 8];
        let read_capacity = [0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        if !self.scsi_read(port, slot, &mut out, &mut input, 1, &read_capacity, &mut capacity)? {
            // A reattached disk may report unit attention on its first command.
            let mut sense = [0; 18];
            if !self.scsi_read(port, slot, &mut out, &mut input, 2, &[3, 0, 0, 0, 18, 0], &mut sense)?
                || sense[2] & 15 != 6
                || !self.scsi_read(port, slot, &mut out, &mut input, 3, &read_capacity, &mut capacity)?
            {
                return Err("USB storage is not ready");
            }
        }
        let last = u32::from_be_bytes(capacity[..4].try_into().unwrap());
        if last == u32::MAX || u32::from_be_bytes(capacity[4..].try_into().unwrap()) != 512 {
            return Err("unsupported USB disk geometry");
        }
        let mut sector = [0; 512];
        if !self.scsi_read(port, slot, &mut out, &mut input, 4, &[0x28, 0, 0, 0, 0, 0, 0, 0, 1, 0], &mut sector)? {
            return Err("USB sector read failed");
        }
        Ok((Storage { port, slot, sectors: last + 1, out, input, tag: 5 }, crate::bootdisk::checksum(&sector)))
    }

    fn port_ready(&self, port: u32) -> bool {
        let ready = PORT_ENABLED | PORT_CONNECTED;
        word(self.regs.port_register(port)) & (ready | CONNECT_CHANGED) == ready
    }

    fn bulk(&mut self, port: u32, slot: u32, endpoint: &mut Endpoint, bytes: u32) -> Result<()> {
        if !self.port_ready(port) { return Err("USB link changed during transfer"); }
        let address = endpoint.ring + endpoint.next * 16;
        let cycle = endpoint.cycle;
        if endpoint.next == 254 {
            Self::trb(address + 16, endpoint.ring, 0, 0, (6<<10) | (1<<1) | cycle);
            endpoint.next = 0;
            endpoint.cycle ^= 1;
        } else {
            endpoint.next += 1;
        }
        Self::trb(address, self.page(4), 0, bytes, (1<<10) | (1<<5) | cycle);
        put(self.regs.door+slot*4, endpoint.dci);
        let (status, flags) = self.event(32, address, Some(port))?;
        if status & 0x00ff_ffff != 0 || flags>>24 != slot || (flags>>16)&31 != endpoint.dci {
            return Err("incomplete bulk transfer");
        }
        Ok(())
    }

    fn scsi_read(&mut self, port: u32, slot: u32, out: &mut Endpoint, input: &mut Endpoint, tag: u32,
        command: &[u8], result: &mut [u8]) -> Result<bool>
    {
        let mut cbw = [0; 31];
        cbw[..4].copy_from_slice(b"USBC");
        cbw[4..8].copy_from_slice(&tag.to_le_bytes());
        cbw[8..12].copy_from_slice(&(result.len() as u32).to_le_bytes());
        cbw[12] = 0x80;
        cbw[14] = command.len() as u8;
        cbw[15..15+command.len()].copy_from_slice(command);
        let buffer = self.page(4) as *mut u8;
        unsafe { ptr::copy_nonoverlapping(cbw.as_ptr(), buffer, cbw.len()); }
        self.bulk(port, slot, out, 31)?;
        self.bulk(port, slot, input, result.len() as u32)?;
        unsafe { ptr::copy_nonoverlapping(buffer, result.as_mut_ptr(), result.len()); }
        self.bulk(port, slot, input, 13)?;
        let csw = unsafe { core::slice::from_raw_parts(buffer, 13) };
        if &csw[..4] != b"USBS" || csw[4..8] != tag.to_le_bytes() || csw[12] > 1
            || (csw[12] == 0 && csw[8..12] != [0; 4]) {
            return Err("USB mass-storage command failed");
        }
        Ok(csw[12] == 0)
    }

    fn power_ports(&self, states: &[u32]) -> u32 {
        let mut powered = 0;
        if self.regs.port_power_control {
            for (index, &state) in states.iter().enumerate() {
                if state & PORT_POWER == 0 {
                    put(self.regs.port_register(index as u32 + 1), (state & PORT_RW_STICKY) | PORT_POWER);
                    powered += 1;
                }
            }
        }
        powered
    }

    fn probe_port(&mut self, port: u32, log: &mut impl Write) -> Result<Option<Storage>> {
        let register = self.regs.port_register(port);
        let state = word(register);
        if state & PORT_CONNECTED == 0 { return Ok(None); }
        if state & PORT_ENABLED == 0 {
            let super_speed = ((state >> 10) & 15) >= 4;
            let reset = if super_speed { 1 << 31 } else { 1 << 4 };
            put(register, (state & PORT_RW_STICKY) | reset);
            let ready = PORT_ENABLED | PORT_CONNECTED;
            if !wait(|| word(register) & (reset | ready) == ready) {
                let _ = writeln!(log, "USB port {}: reset did not enable it (PORTSC {:08x})", port, word(register));
                return Ok(None);
            }
        }
        let speed = (word(register) >> 10) & 15;
        let slot = self.command(9, 0, 0)?;
        if !(1..=self.regs.slots).contains(&slot) { return Err("invalid slot ID"); }
        let mut cursor = 0;
        let result = self.descriptor(port, speed, slot, &mut cursor).and_then(|descriptor| {
            let _ = writeln!(log, "USB port {}: {:04x}:{:04x} device class {:02x}, speed ID {}", port,
                u16::from_le_bytes([descriptor[8], descriptor[9]]), u16::from_le_bytes([descriptor[10], descriptor[11]]),
                descriptor[4], speed);
            self.storage(port, slot, speed, &mut cursor, &descriptor)
        });
        match result {
            Ok((storage, checksum)) => {
                let _ = writeln!(log, "USB storage: {} sectors, LBA 0 read checksum {:08x}", storage.sectors, checksum);
                Ok(Some(storage))
            }
            Err(error) => {
                let _ = writeln!(log, "USB port {}: {}", port, error);
                self.disable_slot(slot)?;
                Ok(None)
            }
        }
    }

    fn probe_ports(&mut self, limit: u32, keep: bool, log: &mut impl Write) -> Result<Option<Storage>> {
        let mut connected = 0;
        let mut reads = 0;
        let mut first_storage = None;
        for port in 1..=limit {
            let register = self.regs.port_register(port);
            let state = word(register);
            if state & PORT_CONNECTED == 0 { continue; }
            connected += 1;
            put(register, (state & PORT_RW_STICKY) | CONNECT_CHANGED);
            if let Some(storage) = self.probe_port(port, log)? {
                if keep { return Ok(Some(storage)); }
                reads += 1;
                if first_storage.is_none() && self.regs.slots > 1 {
                    first_storage = Some(storage);
                } else {
                    self.disable_slot(storage.slot)?;
                }
            }
        }
        if let Some(mut storage) = first_storage {
            if reads > 1 {
                let mut sector = [0; SECTOR];
                if !self.scsi_read(storage.port, storage.slot, &mut storage.out, &mut storage.input,
                    storage.tag, &[0x28, 0, 0, 0, 0, 0, 0, 0, 1, 0], &mut sector)?
                {
                    return Err("first USB disk could not be reread after probing another disk");
                }
                let _ = writeln!(log, "USB storage: first disk still readable after probing another disk");
            }
            self.disable_slot(storage.slot)?;
        }
        let _ = writeln!(log, "USB probe: {} connected of {} root ports, {} storage reads", connected, limit, reads);
        Ok(None)
    }

}

struct Endpoint { dci: u32, packet: u32, burst: u32, ring: u32, next: u32, cycle: u32 }

struct Storage {
    port: u32,
    slot: u32,
    sectors: u32,
    out: Endpoint,
    input: Endpoint,
    tag: u32,
}

fn bulk_configuration(mut bytes: &[u8], speed: u32) -> Result<Option<(u8, Endpoint, Endpoint)>> {
    if bytes.len() < 9 || bytes[0] != 9 || bytes[1] != 2 || bytes[5] == 0 {
        return Err("invalid configuration descriptor");
    }
    let config = bytes[5];
    let (mut selected, mut out, mut input) = (false, None, None);
    bytes = &bytes[9..];
    while !bytes.is_empty() {
        let length = bytes[0] as usize;
        if length < 2 || length > bytes.len() { return Err("invalid configuration item"); }
        let (item, rest) = bytes.split_at(length);
        match item[1] {
            4 if length >= 9 => {
                if selected { break; }
                selected = item[3] == 0 && item[5..8] == [8, 6, 0x50];
            }
            5 if selected && length >= 7 && item[3] & 3 == 2 => {
                let number = u32::from(item[2] & 15);
                let packet = u32::from(u16::from_le_bytes([item[4], item[5]]));
                let valid_packet = match speed {
                    1 => matches!(packet, 8 | 16 | 32 | 64),
                    3 => packet == 512,
                    _ => packet == 1024,
                };
                if number == 0 || !valid_packet { return Err("invalid bulk endpoint"); }
                let incoming = item[2] & 128 != 0;
                let burst = if rest.len() >= 6 && rest[0] == 6 && rest[1] == 0x30 {
                    u32::from(rest[2]).min(15)
                } else { 0 };
                let ep = Endpoint { dci: number*2 + u32::from(incoming), packet, burst, ring: 0, next: 0, cycle: 1 };
                if incoming { input = Some(ep); } else { out = Some(ep); }
            }
            _ => (),
        }
        bytes = rest;
    }
    Ok(out.zip(input).map(|(out, input)| (config, out, input)))
}

fn start_controller(device: Device, log: &mut impl Write, mut snapshots: impl FnMut(&Registers, bool)) -> Result<Session> {
    let regs = Registers::open(device)?;
    let pages = CONTROLLER_PAGES + regs.scratch + regs.slots * SLOT_PAGES;
    let dma = Frames::new(pages as usize).ok_or("not enough DMA memory")?;
    if !wait(|| word(regs.op + 4) & (1 << 11) == 0) { return Err("controller not ready for handoff"); }
    snapshots(&regs, false);
    regs.claim(log)?;
    snapshots(&regs, true);
    if !regs.stop() { return Err("could not stop controller"); }
    put(regs.op, 2);
    if !wait(|| word(regs.op) & 2 == 0 && word(regs.op+4) & (1<<11) == 0) {
        return Err("controller reset timed out");
    }
    unsafe { ptr::write_bytes(dma.base() as *mut u8, 0, (dma.top()-dma.base()) as usize); }
    let (bus, slot, function) = (device.bus, device.slot, device.function);
    let command = pci::read(bus,slot,function,4) as u16;
    pci::write_command(bus,slot,function,command | 4);
    let session = Session { regs, dma, command: 0, command_cycle: 1, dequeue: 0, cycle: 1 };
    session.initialize();
    if wait(|| word(session.regs.op+4) & 1 == 0) { return Ok(session); }
    stop_session(device, session)?;
    Err("controller did not start")
}

fn probe(device: Device, keep: bool, log: &mut impl Write) -> Result<Option<MountedDisk>> {
    let mut initial = [0; MAX_PROBE_PORTS];
    let mut states = [0; MAX_PROBE_PORTS];
    let mut session = start_controller(device, log, |regs, claimed| {
        let limit = regs.ports.min(MAX_PROBE_PORTS as u32) as usize;
        if claimed { regs.read_ports(&mut states[..limit]); }
        else { regs.read_ports(&mut initial[..limit]); }
    })?;
    let limit = session.regs.ports.min(MAX_PROBE_PORTS as u32) as usize;
    let states = &mut states[..limit];
    let initial = &initial[..limit];
    let after_claim = connected_ports(states);
    session.regs.read_ports(states);
    let after_reset = connected_ports(states);
    let powered = session.power_ports(states);
    let start = timer_ticks();
    wait(|| timer_ticks().wrapping_sub(start) >= 100);
    session.regs.read_ports(states);
    let settled = connected_ports(states);
    let _ = writeln!(log, "xHCI links (before/claim/reset/settled): {}/{}/{}/{}",
        connected_ports(initial), after_claim, after_reset, settled);
    if settled == 0 {
        let _ = writeln!(log, "xHCI ports newly powered: {}", powered);
        report_port_states(log, "Before handoff", initial);
        report_port_states(log, "After settling", states);
    }
    let result = session.probe_ports(limit as u32, keep, log);
    if let Ok(Some(storage)) = result {
        return Ok(Some(MountedDisk { device, session, storage, failed: false, tried: 0 }));
    }
    stop_session(device, session)?;
    result.map(|_| None)
}

fn stop_session(device: Device, session: Session) -> Result<()> {
    let stopped = session.regs.stop();
    let (bus, slot, function) = (device.bus, device.slot, device.function);
    let command = pci::read(bus,slot,function,4) as u16;
    pci::write_command(bus,slot,function,command & !4);
    if !stopped {
        core::mem::forget(session.dma);
        return Err("controller did not halt; DMA memory retained until reboot");
    }
    Ok(())
}

struct MountedDisk { device: Device, session: Session, storage: Storage, failed: bool, tried: u32 }
static mut MOUNTED: Option<MountedDisk> = None;
const USB_DISK_LIMIT: usize = 2;
struct Watcher {
    disks: [Option<ActiveDisk>; USB_DISK_LIMIT],
    device: Device,
    session: Session,
    tried: u32,
    connected: u32,
    started: u32,
}
static mut WATCHER: Option<Watcher> = None;
static mut WATCH_STARTED: bool = false;

struct DebugLog;
impl Write for DebugLog {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        crate::debug::write_str(text);
        Ok(())
    }
}

fn adopt_manual_disk() {
    let Some(disk) = (unsafe { (&mut *core::ptr::addr_of_mut!(MOUNTED)).take() }) else { return; };
    let tried = disk.tried | (1 << (disk.storage.port - 1));
    let watcher = Watcher {
        disks: [Some(ActiveDisk { storage: disk.storage, failed: disk.failed }), None],
        device: disk.device, session: disk.session, tried, connected: 0,
        started: timer_ticks().wrapping_sub(100),
    };
    unsafe {
        WATCH_STARTED = true;
        core::ptr::addr_of_mut!(WATCHER).write(Some(watcher));
    }
}

// Call only while the filesystem worker is idle. If a slot cannot be
// disabled, stop the controller before allowing any ring to be reused.
fn remove_watched_disk(index: usize) -> Result<()> {
    crate::diskfs::detach_usb_volume(Some(index));
    let result = {
        let watcher = unsafe { (&mut *core::ptr::addr_of_mut!(WATCHER)).as_mut().unwrap() };
        let disk = watcher.disks[index].take().unwrap();
        watcher.session.disable_slot(disk.storage.slot)
    };
    if result.is_err() { stop_watcher()?; }
    result
}

/// Eject all USB disks through the desktop's shared eject action.
pub(crate) fn eject_storage() -> Result<()> {
    if crate::disk_io::busy() { return Err("file operations are still running"); }
    adopt_manual_disk();
    let mut ejected = false;
    for index in 0..USB_DISK_LIMIT {
        if watched_disk(index).is_some() {
            remove_watched_disk(index)?;
            ejected = true;
        }
    }
    if !ejected { return Err("no USB storage is mounted"); }
    crate::debug::write_str("USB storage: ejected\n");
    crate::system_sounds::play(crate::system_sounds::Event::Disconnect);
    Ok(())
}

fn watched_disk(index: usize) -> Option<&'static ActiveDisk> {
    unsafe { (&*core::ptr::addr_of!(WATCHER)).as_ref()?.disks[index].as_ref() }
}

/// Called while the filesystem worker is idle. The returned flag identifies
/// the change as a mount or a removal, even when other disks remain mounted.
pub(crate) fn poll_storage() -> Option<bool> {
    if crate::bios::available() || !crate::diskfs::is_mounted() || crate::disk_io::busy() { return None; }
    adopt_manual_disk();
    for (index, disk) in USB_DISKS.iter().enumerate() {
        if watched_disk(index).is_some() && !disk.present() {
            let _ = remove_watched_disk(index);
            crate::debug::write_str("USB storage: automatically detached\n");
            crate::system_sounds::play(crate::system_sounds::Event::Disconnect);
            return Some(false);
        }
    }
    if !unsafe { WATCH_STARTED } {
        unsafe { WATCH_STARTED = true; }
        for device in crate::hardware::xhci_devices() {
            match start_controller(device, &mut DebugLog, |_, _| ()) {
                Ok(session) => {
                    let mut states = [0; MAX_PROBE_PORTS];
                    let limit = session.regs.ports.min(MAX_PROBE_PORTS as u32) as usize;
                    session.regs.read_ports(&mut states[..limit]);
                    session.power_ports(&states[..limit]);
                    unsafe { core::ptr::addr_of_mut!(WATCHER).write(Some(Watcher {
                        disks: [None, None], device, session, tried: 0, connected: 0, started: timer_ticks(),
                    })); }
                    break;
                }
                Err(error) => crate::debug::write_fmt(format_args!("USB auto: {}\n", error)),
            }
        }
        return None;
    }
    let watcher = unsafe { (&mut *core::ptr::addr_of_mut!(WATCHER)).as_mut()? };
    if timer_ticks().wrapping_sub(watcher.started) < 100 { return None; }
    let free = watcher.disks.iter().position(Option::is_none);
    let mut candidate = None;
    for port in 1..=watcher.session.regs.ports.min(MAX_PROBE_PORTS as u32) {
        let address = watcher.session.regs.port_register(port);
        let state = word(address);
        let bit = 1 << (port - 1);
        if state & CONNECT_CHANGED != 0 {
            put(address, (state & PORT_RW_STICKY) | CONNECT_CHANGED);
            watcher.tried &= !bit;
            watcher.connected &= !bit;
        }
        if state & PORT_CONNECTED == 0 {
            watcher.tried &= !bit;
            watcher.connected &= !bit;
        } else {
            // Wait for two observations of the same link before resetting the port.
            if watcher.connected & bit != 0 && watcher.tried & bit == 0 && candidate.is_none() && free.is_some() {
                candidate = Some((port, bit));
            }
            watcher.connected |= bit;
        }
    }
    let (port, bit) = candidate?;
    watcher.tried |= bit;
    let index = free?;
    match watcher.session.probe_port(port, &mut DebugLog) {
        Ok(Some(storage)) => {
            watcher.disks[index] = Some(ActiveDisk { storage, failed: false });
            match crate::diskfs::attach_automatic_usb_volume(index) {
                Ok(()) => {
                    crate::debug::write_str("USB storage: automatically mounted\n");
                    crate::system_sounds::play(crate::system_sounds::Event::Connect);
                    return Some(true);
                }
                Err(error) => crate::debug::write_fmt(format_args!("USB auto mount failed: {}\n", error.message())),
            }
            return remove_watched_disk(index).err().map(|_| false);
        }
        Ok(None) => (),
        Err(error) => {
            crate::debug::write_fmt(format_args!("USB auto stopped: {}\n", error));
            let had_volumes = crate::diskfs::usb_mounted();
            let _ = stop_watcher();
            return had_volumes.then_some(false);
        }
    }
    None
}

impl MountedDisk {
    fn present(&self) -> bool {
        !self.failed && self.session.port_ready(self.storage.port)
    }
}

struct ActiveDisk { storage: Storage, failed: bool }

pub(crate) struct UsbDisk(usize);
pub(crate) static USB_DISKS: [UsbDisk; USB_DISK_LIMIT] = [UsbDisk(0), UsbDisk(1)];

impl UsbDisk {
    fn state(&self) -> Option<(&Storage, &Session, bool)> {
        if let Some(disk) = watched_disk(self.0) {
            let watcher = unsafe { (&*core::ptr::addr_of!(WATCHER)).as_ref()? };
            return Some((&disk.storage, &watcher.session, disk.failed));
        }
        if self.0 != 0 { return None; }
        let disk = unsafe { (&*core::ptr::addr_of!(MOUNTED)).as_ref()? };
        Some((&disk.storage, &disk.session, disk.failed))
    }

    pub(crate) fn link_ready(&self) -> bool {
        self.state().is_some_and(|(storage, session, _)| session.port_ready(storage.port))
    }

    pub(crate) fn present(&self) -> bool {
        self.state().is_some_and(|(storage, session, failed)| !failed && session.port_ready(storage.port))
    }

    // Each command fits in the controller's single-page DMA data buffer.
    fn read_batch(&self, block: u32, buffer: &mut [u8]) -> bool {
        let count = (buffer.len() / SECTOR) as u8;
        let success = unsafe {
            let (session, storage, failed) = if let Some(watcher) = (&mut *core::ptr::addr_of_mut!(WATCHER)).as_mut() {
                let Some(disk) = watcher.disks[self.0].as_mut() else { return false; };
                (&mut watcher.session, &mut disk.storage, &mut disk.failed)
            } else {
                if self.0 != 0 { return false; }
                let Some(disk) = (&mut *core::ptr::addr_of_mut!(MOUNTED)).as_mut() else { return false; };
                (&mut disk.session, &mut disk.storage, &mut disk.failed)
            };
            if *failed || !session.port_ready(storage.port) { return false; }
            let [a, b, c, d] = block.to_be_bytes();
            let command = [0x28, 0, a, b, c, d, 0, 0, count, 0];
            let tag = storage.tag;
            storage.tag = tag.wrapping_add(1);
            let flags: u32;
            asm!("pushfd", "pop {0:e}", "sti", out(reg) flags);
            let read = session.scsi_read(storage.port, storage.slot, &mut storage.out, &mut storage.input, tag, &command, buffer);
            if flags & 0x200 == 0 { asm!("cli", options(nostack)); }
            let success = read == Ok(true) && session.port_ready(storage.port);
            *failed = !success;
            success
        };
        if success {crate::disk_io::record(false,count as u32);}
        for _ in 0..count { crate::disk_io::checkpoint(); }
        success
    }
}

impl crate::blockdev::BlockDevice for UsbDisk {
    fn block_size(&self) -> usize { SECTOR }

    fn block_count(&self) -> u32 {
        self.state().map_or(0, |(storage, _, _)| storage.sectors)
    }

    fn write_block(&self, _: u32, _: &[u8]) -> bool { false }

    fn read_block(&self, block: u32, buffer: &mut [u8]) -> bool {
        buffer.get_mut(..SECTOR).is_some_and(|sector| self.read_blocks(block, sector))
    }

    fn read_blocks(&self, mut block: u32, buffer: &mut [u8]) -> bool {
        if buffer.is_empty() { return true; }
        if buffer.len() % SECTOR != 0 { return false; }
        let count = (buffer.len() / SECTOR) as u32;
        if block.checked_add(count).is_none_or(|end| end > self.block_count()) { return false; }
        for chunk in buffer.chunks_mut(PAGE as usize) {
            if !self.read_batch(block, chunk) { return false; }
            block += (chunk.len() / SECTOR) as u32;
        }
        true
    }
}

fn open_storage(log: &mut impl Write) -> Result<()> {
    stop_watcher()?;
    for device in crate::hardware::xhci_devices() {
        match probe(device, true, log) {
            Ok(Some(disk)) => {
                unsafe { core::ptr::addr_of_mut!(MOUNTED).write(Some(disk)); }
                return Ok(());
            }
            Ok(None) => (),
            Err(error) => { let _ = writeln!(log, "USB controller unavailable: {}", error); }
        }
    }
    Err("no compatible USB storage device found")
}

fn stop_watcher() -> Result<()> {
    let watcher = unsafe { (&mut *core::ptr::addr_of_mut!(WATCHER)).take() };
    if let Some(watcher) = watcher {
        crate::diskfs::detach_usb_volume(None);
        stop_session(watcher.device, watcher.session)?;
        unsafe { WATCH_STARTED = false; }
    }
    Ok(())
}

fn close_storage() -> Result<()> {
    crate::diskfs::detach_usb_volume(None);
    let disk = unsafe { (&mut *core::ptr::addr_of_mut!(MOUNTED)).take() };
    if let Some(disk) = disk { stop_session(disk.device, disk.session)?; }
    Ok(())
}

pub(crate) fn command(action: &str) {
    let eject = action.strip_prefix("eject ");
    if !matches!(action, "probe" | "mount" | "unmount") && eject.is_none() {
        crate::println!("Usage: usb probe | usb mount | usb unmount | usb eject LETTER:");
        return;
    }
    if crate::bios::available() || crate::pty::current().is_some() {
        crate::println!("Use USB commands from the physical shell after a UEFI or direct kernel boot.");
        return;
    }
    if crate::disk_io::busy() {
        crate::println!("Wait for file operations before changing USB storage.");
        return;
    }
    if let Some(letter) = eject {
        let [letter, b':'] = letter.trim().as_bytes() else {
            crate::println!("Usage: usb eject LETTER:");
            return;
        };
        let Ok(owner) = crate::diskfs::usb_owner_for_letter(letter.to_ascii_uppercase()) else {
            crate::println!("No USB drive at that letter.");
            return;
        };
        adopt_manual_disk();
        match remove_watched_disk(owner) {
            Ok(()) => {
                crate::system_sounds::play(crate::system_sounds::Event::Disconnect);
                crate::println!("USB disk ejected.");
            }
            Err(error) => crate::println!("USB detach failed: {}.", error),
        }
        return;
    }
    struct Console;
    impl Write for Console {
        fn write_str(&mut self, text: &str) -> fmt::Result {
            self.write_fmt(format_args!("{}", text))
        }

        fn write_fmt(&mut self, args: fmt::Arguments<'_>) -> fmt::Result {
            crate::vga::_print(args);
            crate::debug::write_fmt(args);
            Ok(())
        }
    }
    match action {
        "mount" => {
            if USB_DISKS.iter().any(UsbDisk::present) && crate::diskfs::usb_mounted() {
                crate::println!("USB storage mounted read-only at /VOLUMES/USB.");
                return;
            }
            if !USB_DISKS[0].present() {
                if let Err(error) = close_storage().and_then(|()| open_storage(&mut Console)) {
                    crate::println!("USB mount failed: {}.", error);
                    return;
                }
            }
            if let Err(error) = crate::diskfs::attach_usb_volume() {
                crate::println!("USB mount failed: {}.", error.message());
                if let Err(error) = close_storage() { crate::println!("USB cleanup failed: {}.", error); }
                return;
            }
            crate::system_sounds::play(crate::system_sounds::Event::Connect);
            crate::println!("USB storage mounted read-only at /VOLUMES/USB.");
        }
        "unmount" => match eject_storage() {
            Ok(()) => crate::println!("USB storage detached."),
            Err(error) => crate::println!("USB detach failed: {}.", error),
        },
        _ if crate::diskfs::usb_mounted() => write_probe_report(&mut Console),
        _ => match stop_watcher() {
            Ok(()) => write_probe_report(&mut Console),
            Err(error) => crate::println!("USB probe could not stop the idle controller: {}.", error),
        },
    }
}

pub(crate) fn write_probe_report(log: &mut impl Write) {
    if crate::bios::available() {
        let _ = writeln!(log, "USB probe skipped: native xHCI probing requires UEFI or direct kernel boot.");
        return;
    }
    if let Some(disk) = unsafe { (&*core::ptr::addr_of!(MOUNTED)).as_ref() } {
        let _ = writeln!(log, "USB storage session: port {}, {} sectors, {}.",
            disk.storage.port, disk.storage.sectors, if disk.present() { "available" } else { "detached or failed" });
        return;
    }
    if let Some(watcher) = unsafe { (&*core::ptr::addr_of!(WATCHER)).as_ref() } {
        let limit = watcher.session.regs.ports.min(MAX_PROBE_PORTS as u32) as usize;
        let mut states = [0; MAX_PROBE_PORTS];
        let states = &mut states[..limit];
        watcher.session.regs.read_ports(states);
        let _ = writeln!(log, "xHCI auto: {} connected of {} root ports, no mounted storage", connected_ports(states), limit);
        report_port_states(log, "Current", states);
        return;
    }
    if let Some(watcher) = unsafe { (&*core::ptr::addr_of!(WATCHER)).as_ref() } {
        for disk in watcher.disks.iter().flatten() {
            let _ = writeln!(log, "USB storage session: port {}, {} sectors.",
                disk.storage.port, disk.storage.sectors);
        }
        return;
    }
    let mut found = false;
    for device in crate::hardware::xhci_devices() {
        found = true;
        let _ = writeln!(log, "xHCI {:02x}:{:02x}.{}", device.bus,device.slot,device.function);
        let _ = match probe(device, false, log) {
            Ok(_) => writeln!(log, "USB probe complete."),
            Err(error) => writeln!(log, "USB probe stopped: {}", error),
        };
    }
    if !found { let _ = writeln!(log, "No xHCI controller found."); }
}
