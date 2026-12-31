// A board of 512 models, the most it has with its chip's, half of them the chip's, and of 1024 connections, each from
// one model with a name to another, builds: names of one length that differ only between a long prefix and a long suffix
// (specs/architecture/agenda.md, "Decisions"; signals.md, "Boards"). The compiler limits the steps of a constant, so
// neither the check that the names differ nor a connection's search for one may compare every pair's bytes.
use sim::memory::{Board, Bus, Chip, Connection, Consumer, MAX_TARGETS, Model, ModelId, Producer, Target};
use sim::signal::{Digital, Input, Outputs};

/// Every model's name but for its digits, the three zeros.
const NAME: [u8; 68] = *b"the_net_between_the_connectors_000_of_the_board_that_joins_two_chips";

/// The names, each with its index in the digits.
const NAMES: [&str; MAX_TARGETS] = {
    const BYTES: &[[u8; NAME.len()]; MAX_TARGETS] = &{
        let mut all = [NAME; MAX_TARGETS];
        let mut k = 0;
        while k < all.len() {
            all[k][31] += (k / 100) as u8;
            all[k][32] += (k / 10 % 10) as u8;
            all[k][33] += (k % 10) as u8;
            k += 1;
        }
        all
    };
    let mut names = [""; MAX_TARGETS];
    let mut k = 0;
    while k < names.len() {
        names[k] = match std::str::from_utf8(&BYTES[k]) {
            Ok(name) => name,
            Err(_) => panic!("ASCII"),
        };
        k += 1;
    }
    names
};

/// The models with the names from `FIRST` on, half of all.
const fn half<const FIRST: usize>() -> [Model<Nets>; MAX_TARGETS / 2] {
    let mut all = [Model::named("", |_, _, _| {}); MAX_TARGETS / 2];
    let mut k = 0;
    while k < all.len() {
        all[k] = Model::named(NAMES[FIRST + k], |_, _, _| {});
        k += 1;
    }
    all
}

/// Two lines and two inputs per model.
#[derive(Clone, Debug, PartialEq)]
struct Nets {
    lines: Vec<Outputs<Digital, 2>>,
    inputs: Vec<[Input<Digital>; 2]>,
}

struct Half;
impl Chip for Half {
    type State = Nets;
    const TARGETS: &'static [Target<Nets>] = &[];
    const MODELS: &'static [Model<Nets>] = &half::<0>();
}

/// The outputs of model `K`, and the input `LINE` of the model as far from the last.
struct From<const K: usize>;
struct To<const K: usize, const LINE: usize>;

impl<const K: usize> Producer<Full> for From<K> {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Name(NAMES[K]));
    const OUTPUTS: fn(&mut Nets) -> &mut Self::Outputs = |nets| &mut nets.lines[K];
}

impl<const K: usize, const LINE: usize> Consumer<Full> for To<K, LINE> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Name(NAMES[MAX_TARGETS - 1 - K]));
    const INPUT: fn(&mut Nets) -> &mut Input<Digital> = |nets| &mut nets.inputs[K][LINE];
}

/// The connections of the models `32 * $h + $l`.
macro_rules! row {
    ($h:literal: $($l:literal)*) => {
        [$([
            Connection::of::<From<{ 32 * $h + $l }>, 0, To<{ 32 * $h + $l }, 0>>(),
            Connection::of::<From<{ 32 * $h + $l }>, 1, To<{ 32 * $h + $l }, 1>>(),
        ]),*]
    };
}
macro_rules! rows {
    ($($h:literal)*) => {
        [$(row!($h: 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31)),*]
    };
}

struct Full;
impl Board for Full {
    type Chip = Half;
    type State = Nets;
    const MODELS: &'static [Model<Nets>] = &half::<{ MAX_TARGETS / 2 }>();
    const CONNECTIONS: &'static [Connection<Self>] =
        rows!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15).as_flattened().as_flattened();
    fn chip(state: &Nets) -> &Nets {
        state
    }
    fn chip_mut(state: &mut Nets) -> &mut Nets {
        state
    }
}

fn main() {
    let bus = Bus::<Full>::new(Nets {
        lines: vec![Outputs::new([Digital::LOW; 2]); MAX_TARGETS],
        inputs: vec![[Input::new(Digital::LOW); 2]; MAX_TARGETS],
    });
    assert_eq!(bus.head(), None);
    // The last connection in the order of the producers is from the last model to the first.
    assert_eq!(
        format!("{:?}", <Full as Chip>::CONNECTIONS[1023]),
        format!(
            "Connection {{ from: Some(Name({:?})), to: Some(Name({:?})), .. }}",
            NAMES[511], NAMES[0]
        )
    );
}
