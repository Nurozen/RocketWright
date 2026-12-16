// The exact-solid kernel behind include/rwocc.h, over OpenCascade (R9.8).
//
// rwocc_build walks a B-rep program, the byte format `rw_solid::brep`
// documents, in two passes. The first reads every record and runs the
// program's stack on paper, so bytes that are not a program are refused
// before the kernel is touched. The second executes the records. The walker
// decides nothing about the geometry: which curve a segment is, which way it
// runs (R9.4) and how a spline is fitted (plan D35) are all in the bytes.
//
// Every entry point is fenced (R9.6): a C++ exception of any kind becomes an
// error code and a message for rwocc_last_error(), per thread. Nothing here
// is thread-safe beyond that; the Rust wrapper serialises the calls.
//
// Written against OpenCascade's public headers and reference documentation.
#include "rwocc.h"

#include <APIHeaderSection_MakeHeader.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepAlgoAPI_BooleanOperation.hxx>
#include <BRepAlgoAPI_Common.hxx>
#include <BRepAlgoAPI_Cut.hxx>
#include <BRepAlgoAPI_Fuse.hxx>
#include <BRepBndLib.hxx>
#include <BRepBuilderAPI_MakeEdge.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_MakeVertex.hxx>
#include <BRepBuilderAPI_MakeWire.hxx>
#include <BRepBuilderAPI_Transform.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <BRepGProp.hxx>
#include <BRepOffsetAPI_ThruSections.hxx>
#include <BRepPrimAPI_MakePrism.hxx>
#include <BRepPrimAPI_MakeRevol.hxx>
#include <BRep_Tool.hxx>
#include <Bnd_Box.hxx>
#include <DESTEP_Parameters.hxx>
#include <GC_MakeArcOfCircle.hxx>
#include <GProp_GProps.hxx>
#include <GeomAPI_Interpolate.hxx>
#include <GeomAPI_ProjectPointOnCurve.hxx>
#include <Geom_BSplineCurve.hxx>
#include <Message.hxx>
#include <Message_Messenger.hxx>
#include <NCollection_HArray1.hxx>
#include <NCollection_IndexedMap.hxx>
#include <NCollection_List.hxx>
#include <STEPControl_Reader.hxx>
#include <STEPControl_Writer.hxx>
#include <ShapeUpgrade_UnifySameDomain.hxx>
#include <Standard_Failure.hxx>
#include <Standard_Version.hxx>
#include <StepBasic_Product.hxx>
#include <StepData_StepModel.hxx>
#include <TCollection_HAsciiString.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopTools_ShapeMapHasher.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Edge.hxx>
#include <TopoDS_Face.hxx>
#include <TopoDS_Shape.hxx>
#include <TopoDS_Vertex.hxx>
#include <TopoDS_Wire.hxx>
#include <gp_Ax1.hxx>
#include <gp_Circ.hxx>
#include <gp_Pln.hxx>
#include <gp_Trsf.hxx>
#include <gp_Vec.hxx>

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <new>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

struct RwSolid {
  TopoDS_Shape shape;
};

namespace {

// ---------------------------------------------------------------- errors

// A failure the shim itself found; the fence turns it into the last error.
struct Fail {
  int32_t code;
  std::string message;
};

[[noreturn]] void fail(int32_t code, const std::string& message) { throw Fail{code, message}; }
[[noreturn]] void bad_program(const std::string& message) { fail(RWOCC_PROGRAM, message); }
[[noreturn]] void bad_geometry(const std::string& message) { fail(RWOCC_GEOMETRY, message); }

// Where a build is: the record being read or run, and the last mark.
struct Where {
  uint32_t record = RWOCC_NO_RECORD;
  std::string node, component;
};

struct ErrorState {
  RwError pub{RWOCC_OK, RWOCC_NO_RECORD, "", "", ""};
  std::string message, node, component;

  void clear() {
    message.clear();
    node.clear();
    component.clear();
    publish(RWOCC_OK, RWOCC_NO_RECORD);
  }
  void publish(int32_t code, uint32_t record) {
    pub.code = code;
    pub.record = record;
    pub.message = message.c_str();
    pub.node = node.c_str();
    pub.component = component.c_str();
  }
};

thread_local ErrorState g_err;

void record_error(int32_t code, const std::string& message, const Where* where) noexcept {
  try {
    g_err.message = message.empty() ? "unknown failure" : message;
    g_err.node = where ? where->node : "";
    g_err.component = where ? where->component : "";
    g_err.publish(code, where ? where->record : RWOCC_NO_RECORD);
  } catch (...) {
    g_err.pub = RwError{code, RWOCC_NO_RECORD, "out of memory", "", ""};
  }
}

// OpenCascade's default printers write a banner to stdout on a STEP write
// (F12). They are removed once per process, before the first kernel call.
void quiet() {
  static const bool done = (Message::DefaultMessenger()->ChangePrinters().Clear(), true);
  (void)done;
}

std::string one_line(std::string text) {
  for (char& c : text)
    if (c == '\n' || c == '\r' || c == '\t') c = ' ';
  while (!text.empty() && text.back() == ' ') text.pop_back();
  return text;
}

// Runs f. Whatever it throws becomes the last error: the shim's own failures
// keep their code, the kernel's and the standard library's take `foreign`.
template <class F> int32_t fenced(int32_t foreign, const Where* where, F f) noexcept {
  int32_t code = RWOCC_INTERNAL;
  std::string message;
  try {
    g_err.clear();
    quiet();
    f();
    return RWOCC_OK;
  } catch (const Fail& e) {
    code = e.code;
    try { message = e.message; } catch (...) {}
  } catch (const Standard_Failure& e) {
    code = foreign;
    try {
      message = std::string("the kernel raised ") + e.ExceptionType();
      if (e.what() && *e.what()) message += std::string(": ") + e.what();
      message = one_line(message);
    } catch (...) {}
  } catch (const std::bad_alloc&) {
    code = RWOCC_INTERNAL;
    try { message = "out of memory"; } catch (...) {}
  } catch (const std::exception& e) {
    code = foreign;
    try { message = one_line(std::string("C++ exception: ") + e.what()); } catch (...) {}
  } catch (...) {
    code = RWOCC_INTERNAL;
    try { message = "unknown C++ exception"; } catch (...) {}
  }
  record_error(code, message, where);
  return code;
}

std::string num(double v) {
  char buf[40];
  std::snprintf(buf, sizeof buf, "%.6g", v);
  return buf;
}

// ---------------------------------------------------------------- the format

const uint32_t VERSION = 2;

enum : uint32_t {
  MARK = 1,
  WIRE = 2,
  CIRCLE = 3,
  FACE = 4,
  REVOLVE = 5,
  PRISM = 6,
  LOFT = 7,
  TRANSFORM = 8,
  FUSE = 9,
  CUT = 10,
  COMMON = 11,
  UNIFY = 12,
};

enum : uint32_t { SEG_LINE = 1, SEG_ARC = 2, SEG_SPLINE = 3 };
enum : uint32_t { ARC_CCW = 1, ARC_REVERSED = 2, SPLINE_REVERSED = 1 };

// How far a rotation's rows may be from orthonormal, and a direction from
// unit length; the same bound the lowering holds itself to.
const double RIGID_TOL = 1e-9;
// How far past its axis a revolved face may reach, mm, and how far out of
// the face's plane the axis may lie.
const double AXIS_TOL = 1e-7;
// Fit points closer than this are one point to the interpolation.
const double FIT_CONFUSION = 1e-9;
// The loft's own 3D precision, as the first cut of this shim used.
const double LOFT_PRECISION = 1e-7;

const char* record_name(uint32_t code) {
  switch (code) {
    case MARK: return "mark";
    case WIRE: return "wire";
    case CIRCLE: return "circle";
    case FACE: return "face";
    case REVOLVE: return "revolve";
    case PRISM: return "prism";
    case LOFT: return "loft";
    case TRANSFORM: return "transform";
    case FUSE: return "fuse";
    case CUT: return "cut";
    case COMMON: return "common";
    case UNIFY: return "unify";
    default: return "unknown";
  }
}

// No record.
const size_t NONE = static_cast<size_t>(-1);

struct Pt {
  double u, v;
};
bool same(Pt a, Pt b) { return a.u == b.u && a.v == b.v; }

struct V3 {
  double x, y, z;
};
double dot(V3 a, V3 b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
V3 cross(V3 a, V3 b) { return V3{a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x}; }
V3 sub(V3 a, V3 b) { return V3{a.x - b.x, a.y - b.y, a.z - b.z}; }

// Twelve numbers, row by row, each row `r0 r1 r2 t`.
struct Mat {
  double a[12];
  V3 row(int i) const { return V3{a[4 * i], a[4 * i + 1], a[4 * i + 2]}; }
  V3 col(int k) const { return V3{a[k], a[4 + k], a[8 + k]}; }
  V3 origin() const { return col(3); }
  // The point (u, v) of the frame's plane, in space.
  V3 at(Pt p) const {
    return V3{a[0] * p.u + a[1] * p.v + a[3], a[4] * p.u + a[5] * p.v + a[7], a[8] * p.u + a[9] * p.v + a[11]};
  }
  bool operator==(const Mat& o) const { return std::equal(a, a + 12, o.a); }
  bool rigid() const {
    for (int i = 0; i < 3; i++)
      for (int j = i; j < 3; j++)
        if (std::fabs(dot(row(i), row(j)) - (i == j ? 1.0 : 0.0)) > RIGID_TOL) return false;
    return dot(row(0), cross(row(1), row(2))) > 0.0;
  }
};

struct Seg {
  uint32_t kind = 0;
  bool ccw = false, reversed = false;
  Pt to{}, center{}, mid{};
  double radius = 0, tol = 0, dev = 0;
  std::vector<Pt> fit, check;
  std::vector<double> params, check_params;

  // Where the wire leaves the segment.
  Pt end() const { return kind == SEG_SPLINE ? (reversed ? fit.front() : fit.back()) : to; }
};

struct Rec {
  uint32_t code = 0;
  std::string node, component; // mark
  Mat frame{};                 // wire, circle
  Pt start{}, center{};
  double r = 0;
  std::vector<Seg> segs;
  uint32_t count = 0; // face holes, loft sections, fuse and common operands, cutters
  V3 origin{}, dir{}; // revolve, prism
  Mat m{};            // transform
  // Filled by the paper run. A wire: the revolve that sweeps its face, and
  // the loft it is a section of (NONE when there is none). A loft: its
  // sections' records, first section first.
  size_t revolve = NONE, loft = NONE;
  std::vector<size_t> sections;
};

// Reads little-endian fields by copying bytes; nothing is aligned.
class Reader {
public:
  Reader(const uint8_t* p, size_t n, const char* short_message) : p_(p), n_(n), short_(short_message) {}
  size_t left() const { return n_ - at_; }
  const uint8_t* take(size_t k) {
    if (k > left()) bad_program(short_);
    const uint8_t* q = p_ + at_;
    at_ += k;
    return q;
  }
  uint32_t u32() {
    const uint8_t* q = take(4);
    return uint32_t(q[0]) | uint32_t(q[1]) << 8 | uint32_t(q[2]) << 16 | uint32_t(q[3]) << 24;
  }
  double f64() {
    const uint8_t* q = take(8);
    uint64_t bits = 0;
    for (int i = 7; i >= 0; i--) bits = bits << 8 | q[i];
    double v;
    std::memcpy(&v, &bits, sizeof v);
    if (!std::isfinite(v)) bad_program("a number is not finite");
    return v;
  }
  Pt pt() {
    double u = f64();
    return Pt{u, f64()};
  }
  V3 vec() {
    double x = f64(), y = f64();
    return V3{x, y, f64()};
  }
  Mat mat() {
    Mat m;
    for (double& v : m.a) v = f64();
    return m;
  }
  std::string str() {
    uint32_t n = u32();
    const uint8_t* q = take(n);
    return std::string(reinterpret_cast<const char*>(q), n);
  }
  // A count of items that each need at least `each` bytes of what is left.
  uint32_t count(size_t each) {
    uint32_t n = u32();
    if (n > left() / each) bad_program(short_);
    return n;
  }

private:
  const uint8_t* p_;
  size_t n_;
  size_t at_ = 0;
  const char* short_;
};

Mat rigid_mat(Reader& in, const char* what) {
  Mat m = in.mat();
  if (!m.rigid()) bad_program(std::string(what) + " is not a rotation and a shift");
  return m;
}

Seg read_seg(Reader& in) {
  Seg s;
  s.kind = in.u32();
  switch (s.kind) {
    case SEG_LINE:
      s.to = in.pt();
      break;
    case SEG_ARC: {
      uint32_t flags = in.u32();
      if (flags & ~(ARC_CCW | ARC_REVERSED)) bad_program("an arc has an unknown flag");
      s.ccw = flags & ARC_CCW;
      s.reversed = flags & ARC_REVERSED;
      s.to = in.pt();
      s.center = in.pt();
      s.mid = in.pt();
      s.radius = in.f64();
      if (!(s.radius > 0.0)) bad_program("an arc needs a positive radius");
      break;
    }
    case SEG_SPLINE: {
      uint32_t flags = in.u32();
      if (flags & ~SPLINE_REVERSED) bad_program("a spline has an unknown flag");
      s.reversed = flags & SPLINE_REVERSED;
      uint32_t nf = in.u32();
      uint32_t nc = in.u32();
      s.tol = in.f64();
      s.dev = in.f64();
      if (nf < 2) bad_program("a spline needs two or more fit points");
      if (nf > in.left() / 24 || nc > in.left() / 24) bad_program("the record's payload is shorter than its content needs");
      if (!(s.tol > 0.0)) bad_program("a spline needs a positive tolerance");
      if (!(s.dev >= 0.0)) bad_program("a spline's sample deviation is negative");
      s.fit.reserve(nf);
      for (uint32_t i = 0; i < nf; i++) s.fit.push_back(in.pt());
      s.params.reserve(nf);
      for (uint32_t i = 0; i < nf; i++) s.params.push_back(in.f64());
      for (uint32_t i = 1; i < nf; i++)
        if (!(s.params[i] > s.params[i - 1])) bad_program("a spline's parameters do not increase");
      s.check.reserve(nc);
      for (uint32_t i = 0; i < nc; i++) s.check.push_back(in.pt());
      s.check_params.reserve(nc);
      for (uint32_t i = 0; i < nc; i++) s.check_params.push_back(in.f64());
      // Every check point lies strictly between two fit points, and no two
      // samples share a parameter.
      for (uint32_t i = 0; i < nc; i++) {
        const double t = s.check_params[i];
        if (i > 0 && !(t > s.check_params[i - 1])) bad_program("a spline's check parameters do not increase");
        if (!(t > s.params.front() && t < s.params.back())) bad_program("a spline's check point lies outside its fit points");
        if (std::binary_search(s.params.begin(), s.params.end(), t)) bad_program("a spline's check point has a fit point's parameter");
      }
      break;
    }
    default:
      bad_program("unknown segment kind " + std::to_string(s.kind));
  }
  return s;
}

// The payload of one record. The caller checks that all of it was read.
void read_payload(Rec& r, Reader& in) {
  switch (r.code) {
    case MARK: {
      r.node = in.str();
      uint32_t has = in.u32();
      if (has > 1) bad_program("a mark's component flag is neither 0 nor 1");
      if (has) r.component = in.str();
      break;
    }
    case WIRE: {
      r.frame = rigid_mat(in, "a wire's frame");
      r.start = in.pt();
      uint32_t n = in.count(20);
      if (n < 1) bad_program("a wire needs a segment");
      r.segs.reserve(n);
      Pt at = r.start;
      for (uint32_t i = 0; i < n; i++) {
        Seg s = read_seg(in);
        if (s.kind == SEG_SPLINE && !same(s.reversed ? s.fit.back() : s.fit.front(), at))
          bad_program("segment " + std::to_string(i) + ", a spline, does not start where the one before it ended");
        at = s.end();
        r.segs.push_back(std::move(s));
      }
      if (!same(at, r.start)) bad_program("the wire does not end where it started");
      break;
    }
    case CIRCLE:
      r.frame = rigid_mat(in, "a circle's frame");
      r.center = in.pt();
      r.r = in.f64();
      if (!(r.r > 0.0)) bad_program("a circle needs a positive radius");
      break;
    case FACE:
      r.count = in.u32();
      break;
    case REVOLVE:
      r.origin = in.vec();
      r.dir = in.vec();
      if (std::fabs(dot(r.dir, r.dir) - 1.0) > RIGID_TOL) bad_program("a revolve's axis is not a unit direction");
      break;
    case PRISM:
      r.dir = in.vec();
      if (!(dot(r.dir, r.dir) > 0.0)) bad_program("a prism's direction has no length");
      break;
    case LOFT:
      r.count = in.u32();
      if (r.count < 2) bad_program("a loft needs two or more sections");
      break;
    case TRANSFORM:
      r.m = rigid_mat(in, "a transform");
      break;
    case FUSE:
    case COMMON:
      r.count = in.u32();
      if (r.count < 2) bad_program("it needs two or more operands");
      break;
    case CUT:
      r.count = in.u32();
      if (r.count < 1) bad_program("a cut needs a cutter");
      break;
    case UNIFY:
      break;
    default:
      bad_program("unknown record code " + std::to_string(r.code));
  }
}

// True when two wire records can be sections of one loft: both circles, or
// the same segments with the same parameters.
bool same_section(const Rec& a, const Rec& b) {
  if (a.code != b.code) return false;
  if (a.code == CIRCLE) return true;
  if (a.segs.size() != b.segs.size()) return false;
  for (size_t i = 0; i < a.segs.size(); i++) {
    const Seg &s = a.segs[i], &t = b.segs[i];
    if (s.kind != t.kind || s.ccw != t.ccw || s.reversed != t.reversed) return false;
    if (s.kind == SEG_SPLINE && (s.params != t.params || s.check_params != t.check_params)) return false;
  }
  return true;
}

enum Kind { K_WIRE, K_FACE, K_SOLID };

// What the paper run of the stack holds: the kind, and for a wire or a face
// the record of its (outer) wire.
struct Slot {
  Kind kind;
  size_t wire;
};

Slot pop(std::vector<Slot>& stack, Kind want, const char* what) {
  if (stack.empty() || stack.back().kind != want) bad_program(std::string("it needs ") + what + " on the stack");
  Slot s = stack.back();
  stack.pop_back();
  return s;
}

// Reads the whole program and runs its stack without building anything.
// Throws RWOCC_PROGRAM for anything the format says a walker refuses.
std::vector<Rec> parse(const uint8_t* bytes, size_t len, Where& where) {
  if (!bytes && len) bad_program("no bytes");
  Reader in(bytes, len, "the input ends early");
  if (std::memcmp(in.take(4), "RWBP", 4) != 0) bad_program("the first four bytes are not RWBP");
  uint32_t version = in.u32();
  if (version != VERSION)
    bad_program("it is version " + std::to_string(version) + " and this kernel reads version " + std::to_string(VERSION));
  uint32_t n = in.count(8);

  std::vector<Rec> recs;
  recs.reserve(n);
  std::vector<Slot> stack;
  for (uint32_t i = 0; i < n; i++) {
    where.record = i;
    recs.emplace_back();
    Rec& r = recs.back();
    r.code = in.u32();
    uint32_t size = in.u32();
    Reader payload(in.take(size), size, "the record's payload is shorter than its content needs");
    read_payload(r, payload);
    if (payload.left() != 0) bad_program("the record's payload is longer than its content needs");

    switch (r.code) {
      case MARK:
        where.node = r.node;
        where.component = r.component;
        break;
      case WIRE:
      case CIRCLE:
        stack.push_back(Slot{K_WIRE, i});
        break;
      case FACE: {
        std::vector<size_t> holes;
        for (uint32_t k = 0; k < r.count; k++) holes.push_back(pop(stack, K_WIRE, "a wire for each hole").wire);
        Slot outer = pop(stack, K_WIRE, "an outer wire");
        for (size_t h : holes)
          if (!(recs[h].frame == recs[outer.wire].frame)) bad_program("its wires do not share one frame");
        stack.push_back(Slot{K_FACE, outer.wire});
        break;
      }
      case REVOLVE: {
        size_t outer = pop(stack, K_FACE, "a face").wire;
        recs[outer].revolve = i;
        stack.push_back(Slot{K_SOLID, 0});
        break;
      }
      case PRISM:
        pop(stack, K_FACE, "a face");
        stack.push_back(Slot{K_SOLID, 0});
        break;
      case LOFT: {
        size_t first = 0;
        r.sections.assign(r.count, NONE);
        for (uint32_t k = 0; k < r.count; k++) {
          size_t w = pop(stack, K_WIRE, "a wire for each section").wire;
          if (k == 0) first = w;
          if (!same_section(recs[first], recs[w])) bad_program("its sections do not share one segment list");
          recs[w].loft = i;
          r.sections[r.count - 1 - k] = w;
        }
        stack.push_back(Slot{K_SOLID, 0});
        break;
      }
      case TRANSFORM:
      case UNIFY:
        pop(stack, K_SOLID, "a solid");
        stack.push_back(Slot{K_SOLID, 0});
        break;
      case FUSE:
      case COMMON:
        for (uint32_t k = 0; k < r.count; k++) pop(stack, K_SOLID, "a solid for each operand");
        stack.push_back(Slot{K_SOLID, 0});
        break;
      case CUT:
        for (uint32_t k = 0; k < r.count; k++) pop(stack, K_SOLID, "a solid for each cutter");
        pop(stack, K_SOLID, "a base solid");
        stack.push_back(Slot{K_SOLID, 0});
        break;
      default:
        break;
    }
  }
  where.record = RWOCC_NO_RECORD;
  if (in.left() != 0) bad_program("there are bytes after the last record");
  if (stack.size() != 1 || stack.back().kind != K_SOLID)
    bad_program("the program leaves " + std::to_string(stack.size()) + " items on its stack, not one solid");
  return recs;
}

// ---------------------------------------------------------------- building

typedef NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> ShapeMap;

gp_Pnt pnt(V3 v) { return gp_Pnt(v.x, v.y, v.z); }
gp_Dir dir(V3 v) { return gp_Dir(v.x, v.y, v.z); }

int count_of(const TopoDS_Shape& s, TopAbs_ShapeEnum what) {
  ShapeMap map;
  TopExp::MapShapes(s, what, map);
  return map.Extent();
}

TopoDS_Edge edge_of(BRepBuilderAPI_MakeEdge&& make, size_t seg, const char* what) {
  if (!make.IsDone()) bad_geometry("segment " + std::to_string(seg) + ", " + what + ", is not an edge the kernel can build");
  return make.Edge();
}

// ---------------------------------------------------------------- splines
//
// A spline segment holds every sample of its curve: the fit points and, in
// between, the check points, each at its parameter. The samples are on the
// model's curve, and the polyline through them is within `dev` of it, so a
// spline that stays within `tol - dev` of that polyline is within `tol` of
// the curve. The walker interpolates the fit points, then measures the
// spline (plan D35, R9.3):
//
// - each check point, a sample, may be at most `tol` from the spline;
// - along the spline, at a quarter, a half and three quarters of the way
//   between the parameters of each two neighbouring samples, the spline may
//   be at most `tol - dev` from the polyline;
// - a spline in a revolved wire stays on its samples' side of the axis.
//
// Where the spline misses between two neighbouring fit points, the check
// point half way between them (by count) becomes a fit point too, and the
// spline is fitted again. Where it misses between two neighbouring fit
// points with nothing between them, the middle of their chord, at the
// middle of their parameters, becomes a fit point: it is on the polyline,
// so within `dev` of the curve, and it holds the spline to the chord
// where the samples are too sparse for a cubic (a long straight run next
// to a tight bend swings the spline far off both). The sections of one
// loft share their parameters, so a point added to one section is added
// to all of them, and they keep sharing their fit points. The ceiling: a
// miss between two neighbouring fit points whose chord has been halved
// MAX_SPLITS times, or whose parameters have no number between them. That
// is a RWOCC_SPLINE_FIT failure.

// Most halvings of the chord between two neighbouring samples: a span
// 1/1024 of its chord long is far finer than any tolerance needs.
const int MAX_SPLITS = 10;

// One point a spline segment is fitted through or checked against, in the
// curve's own order: a sample of the curve (depth 0), or the middle of a
// chord between two, halved `depth` times.
struct Sample {
  gp_Pnt p;
  double t;
  int depth;
};

// The samples of a spline segment in space, fit and check points merged by
// parameter (the parse made them strictly increasing), and which are fit
// points.
void samples_of(const Mat& frame, const Seg& s, std::vector<Sample>& out, std::vector<char>& fit) {
  out.clear();
  fit.clear();
  size_t f = 0, c = 0;
  while (f < s.fit.size() || c < s.check.size()) {
    const bool take_fit = c == s.check.size() || (f < s.fit.size() && s.params[f] < s.check_params[c]);
    if (take_fit) {
      out.push_back(Sample{pnt(frame.at(s.fit[f])), s.params[f], 0});
      fit.push_back(1);
      f++;
    } else {
      out.push_back(Sample{pnt(frame.at(s.check[c])), s.check_params[c], 0});
      fit.push_back(0);
      c++;
    }
  }
}

// Distance from p to the segment from a to b.
double chord_distance(const gp_Pnt& p, const gp_Pnt& a, const gp_Pnt& b) {
  const gp_Vec ab(a, b), ap(a, p);
  const double len2 = ab.SquareMagnitude();
  double w = len2 > 0.0 ? ap.Dot(ab) / len2 : 0.0;
  w = std::min(1.0, std::max(0.0, w));
  return p.Distance(gp_Pnt(a.XYZ() + w * ab.XYZ()));
}

// The side of a revolve's axis a revolved wire lies on: points on that side
// have a positive `side`.
struct Side {
  bool on = false;
  gp_Pnt origin;
  gp_Vec across;
  double side(const gp_Pnt& p) const { return gp_Vec(origin, p).Dot(across); }
};

// The cubic (or lower) spline through the samples marked fit, at their
// parameters.
occ::handle<Geom_BSplineCurve> interpolate(const std::vector<Sample>& samples, const std::vector<char>& fit, size_t seg) {
  const int nf = static_cast<int>(std::count(fit.begin(), fit.end(), 1));
  occ::handle<NCollection_HArray1<gp_Pnt>> points = new NCollection_HArray1<gp_Pnt>(1, nf);
  occ::handle<NCollection_HArray1<double>> params = new NCollection_HArray1<double>(1, nf);
  int k = 1;
  for (size_t i = 0; i < samples.size(); i++) {
    if (!fit[i]) continue;
    points->SetValue(k, samples[i].p);
    params->SetValue(k, samples[i].t);
    k++;
  }
  GeomAPI_Interpolate make(points, params, false, FIT_CONFUSION);
  make.Perform();
  if (!make.IsDone()) bad_geometry("segment " + std::to_string(seg) + ": no spline passes through its " + std::to_string(nf) + " fit points");
  return make.Curve();
}

// How far a spline misses, and where.
struct Miss {
  double by = 0.0;  // the distance found
  double may = 0.0; // what it may be
  std::string what; // what was measured
};

// Marks the spans (index of the fit point that starts each) where `curve`
// misses its samples, and keeps the worst miss relative to its bound.
void misses(const occ::handle<Geom_BSplineCurve>& curve, const std::vector<Sample>& samples, const std::vector<char>& fit,
            const Seg& s, const Side& axis, std::vector<char>& bad, Miss& worst) {
  const size_t n = samples.size();
  const double budget = s.tol - s.dev;
  auto miss = [&](size_t span, double by, double may, const char* what) {
    bad[span] = 1;
    if (worst.may <= 0.0 || by / std::max(may, 1e-300) > worst.by / std::max(worst.may, 1e-300)) worst = Miss{by, may, what};
  };
  size_t span = 0;
  for (size_t i = 0; i + 1 < n; i++) {
    if (i > 0 && fit[i]) span = i;
    const double t0 = samples[i].t, t1 = samples[i + 1].t;
    // A check point, a sample of the curve: the spline near its parameter
    // must come within the tolerance of it. (A chord's middle is always a
    // fit point.)
    if (i > 0 && !fit[i]) {
      const gp_Pnt& p = samples[i].p;
      double d = p.Distance(curve->Value(samples[i].t));
      GeomAPI_ProjectPointOnCurve foot(p, curve, samples[i - 1].t, t1);
      if (foot.NbPoints() > 0) d = std::min(d, foot.LowerDistance());
      if (!(d <= s.tol)) miss(span, d, s.tol, "from a sample of the curve");
    }
    for (double w : {0.25, 0.5, 0.75}) {
      const gp_Pnt q = curve->Value(t0 + w * (t1 - t0));
      double d = HUGE_VAL;
      const size_t lo = i >= 2 ? i - 2 : 0, hi = std::min(n - 2, i + 2);
      for (size_t c = lo; c <= hi; c++) d = std::min(d, chord_distance(q, samples[c].p, samples[c + 1].p));
      if (!(d <= budget)) miss(span, d, budget, "from the polyline through the samples");
      if (axis.on && axis.side(q) < -AXIS_TOL) miss(span, -axis.side(q), 0.0, "across the axis it is revolved about");
    }
  }
}

// Fits one spline segment of each record in `group` (one record, or every
// section of a loft) with one shared choice of fit points, refined until
// every spline holds its samples. Returns the curves, in group order.
std::vector<occ::handle<Geom_BSplineCurve>> fit_splines(const std::vector<const Rec*>& group, const std::vector<Side>& axes, size_t seg) {
  std::vector<std::vector<Sample>> samples(group.size());
  std::vector<char> fit, own;
  for (size_t g = 0; g < group.size(); g++) {
    samples_of(group[g]->frame, group[g]->segs[seg], samples[g], g == 0 ? fit : own);
    if (g > 0 && (own != fit || samples[g].size() != samples[0].size()))
      bad_program("the sections of a loft do not split segment " + std::to_string(seg) + " into the same fit and check points");
  }
  const size_t samples_in = fit.size();
  {
    // Samples further from their curve than the whole tolerance leave the
    // spline nothing: no fit through them can be shown to hold it.
    const Seg& s = group[0]->segs[seg];
    if (!(s.dev < s.tol))
      fail(RWOCC_SPLINE_FIT, "segment " + std::to_string(seg) + ": the samples of the curve may be " + num(s.dev) +
                                 " mm off it, which leaves nothing of the " + num(s.tol) + " mm tolerance for the spline");
  }
  std::vector<occ::handle<Geom_BSplineCurve>> curves(group.size());
  for (;;) {
    const size_t n = fit.size();
    std::vector<char> bad(n, 0);
    Miss worst;
    for (size_t g = 0; g < group.size(); g++) {
      curves[g] = interpolate(samples[g], fit, seg);
      misses(curves[g], samples[g], fit, group[g]->segs[seg], axes[g], bad, worst);
    }
    if (std::find(bad.begin(), bad.end(), 1) == bad.end()) return curves;
    // Refine every span that missed: its middle check point becomes a fit
    // point, or, with none, the middle of its chord is added as one.
    std::vector<size_t> split; // spans (by first index) whose chord is halved
    for (size_t a = 0; a < n; a++) {
      if (!bad[a]) continue;
      size_t b = a + 1;
      while (b < n && !fit[b]) b++;
      if (b - a > 1) {
        fit[a + (b - a) / 2] = 1;
        continue;
      }
      const Sample &p = samples[0][a], &q = samples[0][b];
      const double mid = 0.5 * (p.t + q.t);
      if (std::max(p.depth, q.depth) >= MAX_SPLITS || !(mid > p.t && mid < q.t)) {
        const Seg& s = group[0]->segs[seg];
        std::string bound = worst.may > 0.0 ? ", over the " + num(worst.may) + " mm it may be" : "";
        if (worst.may > 0.0 && s.dev > 0.0)
          bound += " (the " + num(s.tol) + " mm tolerance less the " + num(s.dev) + " mm the samples may be off the curve)";
        fail(RWOCC_SPLINE_FIT, "segment " + std::to_string(seg) + ": the spline through all " + std::to_string(samples_in) +
                                   " samples of the curve, refined as far as it goes, is " + num(worst.by) + " mm " + worst.what + bound);
      }
      split.push_back(a);
    }
    if (split.empty()) continue;
    // Insert from the end, so the indices before stay put.
    for (size_t k = split.size(); k-- > 0;) {
      const size_t a = split[k];
      for (std::vector<Sample>& list : samples) {
        const Sample &p = list[a], &q = list[a + 1];
        const Sample m{gp_Pnt(0.5 * (p.p.XYZ() + q.p.XYZ())), 0.5 * (p.t + q.t), std::max(p.depth, q.depth) + 1};
        list.insert(list.begin() + static_cast<std::ptrdiff_t>(a) + 1, m);
      }
      fit.insert(fit.begin() + static_cast<std::ptrdiff_t>(a) + 1, 1);
    }
  }
}

// The side of the axis the revolve `rev` sweeps wire record `w` about, from
// the wire's samples, fit and check points alike.
Side side_of(const Rec& w, const Rec& rev) {
  Side out;
  out.origin = pnt(rev.origin);
  const V3 a = cross(w.frame.col(2), rev.dir);
  out.across = gp_Vec(a.x, a.y, a.z);
  double far = 0.0;
  auto see = [&](Pt p) {
    const double d = out.side(pnt(w.frame.at(p)));
    if (std::fabs(d) > std::fabs(far)) far = d;
  };
  see(w.start);
  for (const Seg& s : w.segs) {
    for (Pt p : s.fit) see(p);
    for (Pt p : s.check) see(p);
    if (s.kind != SEG_SPLINE) see(s.to);
  }
  if (std::fabs(far) > AXIS_TOL) {
    out.on = true;
    if (far < 0.0) out.across.Reverse();
  }
  return out;
}

// The fitted curves of every spline segment of wire record `i`, by segment
// (null for the others); for a loft's section, every section of that loft
// is fitted with it. `fitted` holds them by record.
void fit_record(const std::vector<Rec>& recs, size_t i, std::vector<std::vector<occ::handle<Geom_BSplineCurve>>>& fitted) {
  if (!fitted[i].empty()) return;
  std::vector<size_t> group = recs[i].loft == NONE ? std::vector<size_t>{i} : recs[recs[i].loft].sections;
  std::vector<const Rec*> members;
  std::vector<Side> axes;
  for (size_t g : group) {
    members.push_back(&recs[g]);
    axes.push_back(recs[g].revolve == NONE ? Side{} : side_of(recs[g], recs[recs[g].revolve]));
    fitted[g].assign(recs[g].segs.size(), occ::handle<Geom_BSplineCurve>());
  }
  for (size_t seg = 0; seg < recs[i].segs.size(); seg++) {
    if (recs[i].segs[seg].kind != SEG_SPLINE) continue;
    std::vector<occ::handle<Geom_BSplineCurve>> curves = fit_splines(members, axes, seg);
    for (size_t g = 0; g < group.size(); g++) fitted[group[g]][seg] = curves[g];
  }
}

// A closed wire from a wire record. The wire's corners are shared vertices,
// so it is closed by construction and not by a tolerance.
TopoDS_Wire wire_of(const Rec& r, const std::vector<occ::handle<Geom_BSplineCurve>>& curves, std::vector<TopoDS_Edge>& edges) {
  const size_t n = r.segs.size();
  std::vector<Pt> at(n + 1);
  at[0] = r.start;
  for (size_t i = 0; i < n; i++) at[i + 1] = r.segs[i].end();
  std::vector<TopoDS_Vertex> corner(n);
  for (size_t i = 0; i < n; i++) corner[i] = BRepBuilderAPI_MakeVertex(pnt(r.frame.at(at[i])));

  BRepBuilderAPI_MakeWire wire;
  for (size_t i = 0; i < n; i++) {
    const Seg& s = r.segs[i];
    const TopoDS_Vertex &from = corner[i], &to = corner[(i + 1) % n];
    const gp_Pnt p0 = pnt(r.frame.at(at[i])), p1 = pnt(r.frame.at(at[i + 1]));
    TopoDS_Edge edge;
    if (s.kind == SEG_LINE) {
      edge = edge_of(BRepBuilderAPI_MakeEdge(from, to), i, "a line");
    } else if (s.kind == SEG_ARC) {
      // A reversed arc's circle is built from the far end back (R9.4), and
      // the edge is then turned to run with the wire.
      const gp_Pnt mid = pnt(r.frame.at(s.mid));
      GC_MakeArcOfCircle arc(s.reversed ? p1 : p0, mid, s.reversed ? p0 : p1);
      if (!arc.IsDone()) bad_geometry("segment " + std::to_string(i) + ": its arc's three points lie on one line");
      edge = edge_of(BRepBuilderAPI_MakeEdge(arc.Value(), s.reversed ? to : from, s.reversed ? from : to), i, "an arc");
      if (s.reversed) edge.Reverse();
    } else {
      edge = edge_of(BRepBuilderAPI_MakeEdge(curves[i], s.reversed ? to : from, s.reversed ? from : to), i, "a spline");
      if (s.reversed) edge.Reverse();
    }
    wire.Add(edge);
    if (!wire.IsDone()) bad_geometry("segment " + std::to_string(i) + " does not join the wire");
    edges.push_back(wire.Edge());
  }
  TopoDS_Wire w = wire.Wire();
  if (!BRep_Tool::IsClosed(w)) bad_geometry("the wire is not closed");
  return w;
}

TopoDS_Wire circle_of(const Rec& r, std::vector<TopoDS_Edge>& edges) {
  gp_Ax2 ax(pnt(r.frame.at(r.center)), dir(r.frame.col(2)), dir(r.frame.col(0)));
  BRepBuilderAPI_MakeEdge edge(gp_Circ(ax, r.r));
  if (!edge.IsDone()) bad_geometry("the circle is not an edge the kernel can build");
  BRepBuilderAPI_MakeWire wire(edge.Edge());
  if (!wire.IsDone()) bad_geometry("the circle is not a wire the kernel can build");
  edges.push_back(wire.Edge());
  return wire.Wire();
}

double face_area(const TopoDS_Face& f) {
  GProp_GProps g;
  BRepGProp::SurfaceProperties(f, g);
  return g.Mass();
}

// The planar face in a frame's plane, normal along the frame's +Z. Every
// wire arrives counter-clockwise; a hole is turned round here.
TopoDS_Face face_of(const Mat& frame, const TopoDS_Wire& outer, const std::vector<TopoDS_Wire>& holes) {
  gp_Pln plane(gp_Ax3(pnt(frame.origin()), dir(frame.col(2)), dir(frame.col(0))));
  BRepBuilderAPI_MakeFace make(plane, outer, true);
  if (!make.IsDone()) bad_geometry("the outer wire does not bound a face");
  for (const TopoDS_Wire& hole : holes) make.Add(TopoDS::Wire(hole.Reversed()));
  if (!make.IsDone()) bad_geometry("a hole cannot be added to the face");
  TopoDS_Face face = make.Face();
  if (!(face_area(face) > 0.0)) bad_geometry("the face has no area (its outer wire runs clockwise, or its holes cover it)");
  if (!BRepCheck_Analyzer(face).IsValid()) bad_geometry("the face is invalid (a wire crosses itself, or two wires touch or cross)");
  return face;
}

// The points that bound a wire record's extent well enough to tell which
// side of an axis it lies on.
std::vector<V3> control_points(const Rec& r) {
  std::vector<V3> out;
  if (r.code == CIRCLE) {
    for (int k = 0; k < 4; k++) {
      double du = k == 0 ? r.r : k == 1 ? -r.r : 0.0, dv = k == 2 ? r.r : k == 3 ? -r.r : 0.0;
      out.push_back(r.frame.at(Pt{r.center.u + du, r.center.v + dv}));
    }
    return out;
  }
  out.push_back(r.frame.at(r.start));
  for (const Seg& s : r.segs) {
    if (s.kind == SEG_SPLINE) {
      for (Pt p : s.fit) out.push_back(r.frame.at(p));
      for (Pt p : s.check) out.push_back(r.frame.at(p));
    } else {
      if (s.kind == SEG_ARC) out.push_back(r.frame.at(s.mid));
      out.push_back(r.frame.at(s.to));
    }
  }
  return out;
}

// A revolved face lies in a plane that holds the axis, on one side of it.
void check_axis(const Rec& outer, const Rec& revolve) {
  const V3 normal = outer.frame.col(2);
  if (std::fabs(dot(revolve.dir, normal)) > RIGID_TOL || std::fabs(dot(sub(revolve.origin, outer.frame.origin()), normal)) > AXIS_TOL)
    bad_geometry("the axis does not lie in the plane of the face");
  const V3 across = cross(normal, revolve.dir);
  double low = 0.0, high = 0.0;
  for (V3 p : control_points(outer)) {
    double side = dot(sub(p, revolve.origin), across);
    low = std::min(low, side);
    high = std::max(high, side);
  }
  if (low < -AXIS_TOL && high > AXIS_TOL) bad_geometry("the face crosses the axis it is revolved about");
}

TopoDS_Shape boolean_of(BRepAlgoAPI_BooleanOperation&& op, const TopoDS_Shape& object, const std::vector<TopoDS_Shape>& tools, const char* what) {
  NCollection_List<TopoDS_Shape> objects, tool_list;
  objects.Append(object);
  for (const TopoDS_Shape& t : tools) tool_list.Append(t);
  op.SetArguments(objects);
  op.SetTools(tool_list);
  op.SetRunParallel(false);
  op.SetNonDestructive(true);
  op.Build();
  if (op.HasErrors()) {
    std::ostringstream os;
    op.DumpErrors(os);
    bad_geometry(std::string("the ") + what + " failed: " + one_line(os.str()));
  }
  TopoDS_Shape result = op.Shape();
  if (result.IsNull()) bad_geometry(std::string("the ") + what + " returned nothing");
  return result;
}

struct Item {
  Kind kind;
  TopoDS_Shape shape;
  const Rec* wire; // a wire's record, or a face's outer wire
  // A wire's edges in segment order, as the wire holds them.
  std::vector<TopoDS_Edge> edges;
};

// The capped ruled solid through a loft's sections: segment k of each
// section joined to segment k of the next by straight lines between points
// of equal parameter. The lowering already made the sections correspond
// segment by segment, so the kernel's own compatibility pass, which
// re-matches the sections' vertices and can join a segment to another one
// (a twisted solid, valid and closed but short of its volume), is turned
// off. Then every lateral face is checked to join the two edges it was
// asked to: the solid has one face per segment per span and two caps, and
// the face each edge of a section sweeps also holds the same segment's
// edge of the next section. A loft that fails either is refused.
TopoDS_Shape loft_of(const std::vector<Item>& sections) {
  const size_t segs = sections.front().edges.size();
  for (size_t k = 0; k < sections.size(); k++) {
    const Item& s = sections[k];
    if (s.edges.size() != segs || static_cast<size_t>(count_of(s.shape, TopAbs_EDGE)) != segs)
      bad_geometry("loft section " + std::to_string(k) + " has " + std::to_string(count_of(s.shape, TopAbs_EDGE)) +
                   " edges where the first has " + std::to_string(segs));
  }
  BRepOffsetAPI_ThruSections loft(true, true, LOFT_PRECISION);
  loft.CheckCompatibility(false);
  for (const Item& s : sections) loft.AddWire(TopoDS::Wire(s.shape));
  loft.Build();
  if (!loft.IsDone()) bad_geometry("the loft did not complete");
  TopoDS_Shape solid = loft.Shape();
  const size_t want = segs * (sections.size() - 1) + 2;
  const size_t faces = static_cast<size_t>(count_of(solid, TopAbs_FACE));
  if (faces != want)
    bad_geometry("the loft has " + std::to_string(faces) + " faces where its sections make " + std::to_string(want) +
                 ": the kernel did not join segment to segment");
  for (size_t k = 0; k + 1 < sections.size(); k++) {
    for (size_t e = 0; e < segs; e++) {
      const TopoDS_Shape& face = loft.GeneratedFace(sections[k].edges[e]);
      ShapeMap bounds;
      if (!face.IsNull()) TopExp::MapShapes(face, TopAbs_EDGE, bounds);
      if (face.IsNull() || !bounds.Contains(sections[k].edges[e]) || !bounds.Contains(sections[k + 1].edges[e]))
        bad_geometry("the loft does not join segment " + std::to_string(e) + " of section " + std::to_string(k) +
                     " to the same segment of section " + std::to_string(k + 1));
    }
  }
  return solid;
}

// Executes a parsed program. The stack was run on paper by parse(), so every
// pop here finds what it needs.
TopoDS_Shape run(const std::vector<Rec>& recs, Where& where) {
  std::vector<Item> stack;
  auto pop = [&stack]() {
    Item it = stack.back();
    stack.pop_back();
    return it;
  };
  auto pop_solids = [&](uint32_t n) {
    std::vector<TopoDS_Shape> out(n);
    for (uint32_t k = n; k-- > 0;) out[k] = pop().shape;
    return out;
  };
  where = Where{};
  std::vector<std::vector<occ::handle<Geom_BSplineCurve>>> fitted(recs.size());
  for (size_t i = 0; i < recs.size(); i++) {
    const Rec& r = recs[i];
    where.record = static_cast<uint32_t>(i);
    switch (r.code) {
      case MARK:
        where.node = r.node;
        where.component = r.component;
        break;
      case WIRE: {
        std::vector<TopoDS_Edge> edges;
        fit_record(recs, i, fitted);
        TopoDS_Wire w = wire_of(r, fitted[i], edges);
        stack.push_back(Item{K_WIRE, w, &r, std::move(edges)});
        break;
      }
      case CIRCLE: {
        std::vector<TopoDS_Edge> edges;
        TopoDS_Wire w = circle_of(r, edges);
        stack.push_back(Item{K_WIRE, w, &r, std::move(edges)});
        break;
      }
      case FACE: {
        std::vector<TopoDS_Wire> holes(r.count);
        for (uint32_t k = r.count; k-- > 0;) holes[k] = TopoDS::Wire(pop().shape);
        Item outer = pop();
        stack.push_back(Item{K_FACE, face_of(outer.wire->frame, TopoDS::Wire(outer.shape), holes), outer.wire, {}});
        break;
      }
      case REVOLVE: {
        Item face = pop();
        check_axis(*face.wire, r);
        BRepPrimAPI_MakeRevol make(face.shape, gp_Ax1(pnt(r.origin), dir(r.dir)));
        if (!make.IsDone()) bad_geometry("the revolve did not complete");
        stack.push_back(Item{K_SOLID, make.Shape(), nullptr, {}});
        break;
      }
      case PRISM: {
        Item face = pop();
        const double along = dot(r.dir, face.wire->frame.col(2));
        if (!(std::fabs(along) > 1e-12 * std::sqrt(dot(r.dir, r.dir)))) bad_geometry("the prism's direction lies in the plane of its face");
        BRepPrimAPI_MakePrism make(face.shape, gp_Vec(r.dir.x, r.dir.y, r.dir.z));
        if (!make.IsDone()) bad_geometry("the prism did not complete");
        stack.push_back(Item{K_SOLID, make.Shape(), nullptr, {}});
        break;
      }
      case LOFT: {
        std::vector<Item> sections(r.count);
        for (uint32_t k = r.count; k-- > 0;) sections[k] = pop();
        stack.push_back(Item{K_SOLID, loft_of(sections), nullptr, {}});
        break;
      }
      case TRANSFORM: {
        Item solid = pop();
        gp_Trsf t;
        const double* m = r.m.a;
        t.SetValues(m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], m[9], m[10], m[11]);
        BRepBuilderAPI_Transform make(solid.shape, t, true);
        if (!make.IsDone()) bad_geometry("the transform did not complete");
        stack.push_back(Item{K_SOLID, make.Shape(), nullptr, {}});
        break;
      }
      case FUSE: {
        std::vector<TopoDS_Shape> parts = pop_solids(r.count);
        TopoDS_Shape first = parts.front();
        parts.erase(parts.begin());
        stack.push_back(Item{K_SOLID, boolean_of(BRepAlgoAPI_Fuse(), first, parts, "fuse"), nullptr, {}});
        break;
      }
      case CUT: {
        std::vector<TopoDS_Shape> cutters = pop_solids(r.count);
        Item base = pop();
        TopoDS_Shape left = boolean_of(BRepAlgoAPI_Cut(), base.shape, cutters, "cut");
        if (count_of(left, TopAbs_SOLID) == 0) bad_geometry("the cut leaves nothing of its base");
        stack.push_back(Item{K_SOLID, left, nullptr, {}});
        break;
      }
      case COMMON: {
        // The kernel's common takes what its first group shares with the
        // union of the second, so "what all operands share" is a chain.
        std::vector<TopoDS_Shape> parts = pop_solids(r.count);
        TopoDS_Shape shared = parts.front();
        for (size_t k = 1; k < parts.size(); k++) {
          shared = boolean_of(BRepAlgoAPI_Common(), shared, std::vector<TopoDS_Shape>{parts[k]}, "common");
          if (count_of(shared, TopAbs_SOLID) == 0) bad_geometry("the operands of the common share no volume");
        }
        stack.push_back(Item{K_SOLID, shared, nullptr, {}});
        break;
      }
      case UNIFY: {
        Item solid = pop();
        // Edges and faces, not B-spline concatenation.
        ShapeUpgrade_UnifySameDomain unify(solid.shape, true, true, false);
        unify.Build();
        TopoDS_Shape merged = unify.Shape();
        if (merged.IsNull()) bad_geometry("merging faces on one surface returned nothing");
        stack.push_back(Item{K_SOLID, merged, nullptr, {}});
        break;
      }
      default:
        break;
    }
    if (!stack.empty() && stack.back().shape.IsNull()) bad_geometry(std::string("the ") + record_name(r.code) + " built nothing");
  }
  TopoDS_Shape result = stack.back().shape;
  if (count_of(result, TopAbs_SOLID) == 0) bad_geometry("the program built no solid");
  return result;
}

// ---------------------------------------------------------------- checking

int surface_slot(const TopoDS_Face& face) {
  switch (BRepAdaptor_Surface(face, false).GetType()) {
    case GeomAbs_Plane: return 0;
    case GeomAbs_Cylinder: return 1;
    case GeomAbs_Cone: return 2;
    case GeomAbs_Sphere: return 3;
    case GeomAbs_Torus: return 4;
    case GeomAbs_BSplineSurface: return 5;
    case GeomAbs_BezierSurface: return 6;
    case GeomAbs_SurfaceOfRevolution: return 7;
    case GeomAbs_SurfaceOfExtrusion: return 8;
    case GeomAbs_OffsetSurface: return 9;
    default: return 10;
  }
}

void check(const TopoDS_Shape& shape, RwCheck& out, uint32_t* shells_per_solid, size_t cap) {
  ShapeMap solids, shells, faces, edges;
  TopExp::MapShapes(shape, TopAbs_SOLID, solids);
  TopExp::MapShapes(shape, TopAbs_SHELL, shells);
  TopExp::MapShapes(shape, TopAbs_FACE, faces);
  TopExp::MapShapes(shape, TopAbs_EDGE, edges);
  out = RwCheck{};
  out.valid = BRepCheck_Analyzer(shape).IsValid() ? 1 : 0;
  out.solids = static_cast<uint32_t>(solids.Extent());
  out.shells = static_cast<uint32_t>(shells.Extent());
  out.faces = static_cast<uint32_t>(faces.Extent());
  out.edges = static_cast<uint32_t>(edges.Extent());
  bool closed = shells.Extent() > 0;
  for (int i = 1; i <= shells.Extent(); i++) closed = closed && BRep_Tool::IsClosed(shells.FindKey(i));
  out.closed = closed ? 1 : 0;

  for (int i = 1; i <= solids.Extent() && static_cast<size_t>(i) <= cap; i++)
    shells_per_solid[i - 1] = static_cast<uint32_t>(count_of(solids.FindKey(i), TopAbs_SHELL));

  // The edge-to-face map: every use of an edge by a face. A seam is used
  // twice by its own face, so a watertight manifold shape uses every edge
  // exactly twice (F14).
  ShapeMap used;
  std::vector<uint32_t> uses;
  for (int i = 1; i <= faces.Extent(); i++) {
    const TopoDS_Face& face = TopoDS::Face(faces.FindKey(i));
    for (TopExp_Explorer ex(face, TopAbs_EDGE); ex.More(); ex.Next()) {
      size_t k = static_cast<size_t>(used.Add(ex.Current()));
      if (uses.size() < k) uses.resize(k, 0);
      uses[k - 1]++;
    }
    out.surfaces[surface_slot(face)]++;
  }
  for (size_t k = 0; k < uses.size(); k++) {
    if (uses[k] == 1 && !BRep_Tool::Degenerated(TopoDS::Edge(used.FindKey(static_cast<int>(k) + 1)))) out.free_edges++;
    if (uses[k] > 2) out.nonmanifold_edges++;
  }
}

occ::handle<TCollection_HAsciiString> text(const char* s) { return new TCollection_HAsciiString(s ? s : ""); }

// The read-back's shape fixing: the reader's defaults with every repair
// that would change the file's geometry or topology turned off.
DE_ShapeFixParameters read_back_fixes() {
  DE_ShapeFixParameters p = DESTEP_Parameters::GetDefaultShapeFixParameters();
  using M = DE_ShapeFixParameters::FixMode;
  for (M* mode : {&p.FixSelfIntersectionMode, &p.FixIntersectingWiresMode, &p.FixLoopWiresMode, &p.FixSelfIntersectingEdgeMode,
                  &p.FixIntersectingEdgesMode, &p.FixNonAdjacentIntersectingEdgesMode, &p.FixSmallAreaWireMode,
                  &p.RemoveSmallAreaFaceMode, &p.FixSplitFaceMode, &p.FixSmallMode})
    *mode = M::NotFix;
  return p;
}

} // namespace

extern "C" {

const RwError* rwocc_last_error(void) { return &g_err.pub; }

const char* rwocc_kernel(void) { return "OpenCascade " OCC_VERSION_COMPLETE; }

void rwocc_bytes_free(uint8_t* bytes) { std::free(bytes); }

void rwocc_free(RwSolid* solid) {
  fenced(RWOCC_INTERNAL, nullptr, [&]() { delete solid; });
}

RwSolid* rwocc_build(const uint8_t* program, size_t len) {
  Where where;
  RwSolid* out = nullptr;
  fenced(RWOCC_GEOMETRY, &where, [&]() {
    std::vector<Rec> recs = parse(program, len, where);
    out = new RwSolid{run(recs, where)};
  });
  return out;
}

int32_t rwocc_check(const RwSolid* solid, RwCheck* out, uint32_t* shells_per_solid, size_t cap) {
  return fenced(RWOCC_INTERNAL, nullptr, [&]() {
    if (!solid || !out || (cap && !shells_per_solid)) fail(RWOCC_INTERNAL, "a null argument");
    check(solid->shape, *out, shells_per_solid, cap);
  });
}

int32_t rwocc_measure(const RwSolid* solid, double eps, RwMeasure* out) {
  return fenced(RWOCC_MEASURE, nullptr, [&]() {
    if (!solid || !out) fail(RWOCC_INTERNAL, "a null argument");
    if (!(eps > 0.0 && eps < 1.0)) fail(RWOCC_MEASURE, "the volume's relative error must be between 0 and 1");
    // Adaptive Gauss-Kronrod (F17): closed shells only, spans of each
    // B-spline face taken one by one. A negative return is a failure.
    GProp_GProps props;
    const double reached = BRepGProp::VolumePropertiesGK(solid->shape, props, eps, true, true);
    if (!(reached >= 0.0)) fail(RWOCC_MEASURE, "the adaptive volume integration failed");
    const double volume = props.Mass();
    if (!std::isfinite(volume)) fail(RWOCC_MEASURE, "the volume is not a number");
    Bnd_Box box;
    BRepBndLib::AddOptimal(solid->shape, box, false, false);
    if (box.IsVoid()) fail(RWOCC_MEASURE, "the shape has no extent");
    const gp_Pnt low = box.CornerMin(), high = box.CornerMax();
    *out = RwMeasure{volume, reached, {low.X(), low.Y(), low.Z()}, {high.X(), high.Y(), high.Z()}};
  });
}

int32_t rwocc_write_step(const RwSolid* solid, const RwStepHeader* header, uint8_t** out, size_t* len) {
  return fenced(RWOCC_WRITE, nullptr, [&]() {
    if (!solid || !header || !out || !len) fail(RWOCC_INTERNAL, "a null argument");
    // Default-constructed parameters, so nothing is read from the kernel's
    // process-wide settings; the three the file depends on are set here.
    DESTEP_Parameters params;
    params.WriteSchema = DESTEP_Parameters::WriteMode_StepSchema_AP214IS;
    params.WriteUnit = UnitsMethods_LengthUnit_Millimeter;
    params.WriteAssembly = DESTEP_Parameters::WriteMode_Assembly_Off;
    params.WriteProductName = header->product ? header->product : "";
    STEPControl_Writer writer;
    if (writer.Transfer(solid->shape, STEPControl_AsIs, params, true) != IFSelect_RetDone) fail(RWOCC_WRITE, "the shape could not be translated to STEP");
    // The kernel names products from a counter that lives as long as the
    // process and stamps the header with the clock (F13): both are
    // overwritten on every write.
    occ::handle<StepData_StepModel> model = writer.Model();
    for (int i = 1; i <= model->NbEntities(); i++) {
      occ::handle<StepBasic_Product> product = occ::handle<StepBasic_Product>::DownCast(model->Value(i));
      if (!product.IsNull()) {
        product->SetId(text(header->product));
        product->SetName(text(header->product));
      }
    }
    APIHeaderSection_MakeHeader head(model);
    head.SetName(text(header->name));
    head.SetTimeStamp(text(header->timestamp));
    head.SetAuthorValue(1, text(header->author));
    head.SetOrganizationValue(1, text(header->organization));
    head.SetPreprocessorVersion(text(header->preprocessor));
    head.SetOriginatingSystem(text(header->originating_system));
    head.SetAuthorisation(text(header->authorisation));
    std::ostringstream os;
    if (writer.WriteStream(os) != IFSelect_RetDone) fail(RWOCC_WRITE, "the STEP model could not be written");
    const std::string file = os.str();
    uint8_t* bytes = static_cast<uint8_t*>(std::malloc(file.size() ? file.size() : 1));
    if (!bytes) fail(RWOCC_INTERNAL, "out of memory");
    std::memcpy(bytes, file.data(), file.size());
    *out = bytes;
    *len = file.size();
  });
}

RwSolid* rwocc_read_step(const uint8_t* bytes, size_t len) {
  RwSolid* out = nullptr;
  fenced(RWOCC_READ, nullptr, [&]() {
    if (!bytes && len) fail(RWOCC_INTERNAL, "a null argument");
    std::istringstream is(std::string(reinterpret_cast<const char*>(bytes), len));
    DESTEP_Parameters params;
    STEPControl_Reader reader;
    if (reader.ReadStream("memory", params, is) != IFSelect_RetDone) fail(RWOCC_READ, "the bytes are not a STEP file the kernel can read");
    // The reader's shape processing stays on for what a STEP file never
    // holds and the kernel needs (the edge at a pole, a seam's second
    // curve, curves in each face's parameters): read without any of it,
    // a revolved face's wire does not close and its volume comes out
    // negative. Off are the repairs that change what the file says, which
    // are also most of the read's time (resolving self-intersections cost
    // minutes on a long freeform outline): crossing or looping wires and
    // edges, and small faces or wires dropped or faces split. A file with
    // such a fault then reads back with it, and the check sees it.
    reader.SetShapeFixParameters(read_back_fixes());
    reader.TransferRoots();
    if (reader.NbShapes() < 1) fail(RWOCC_READ, "the STEP file holds no shape");
    TopoDS_Shape shape = reader.OneShape();
    if (shape.IsNull()) fail(RWOCC_READ, "the STEP file holds no shape");
    out = new RwSolid{shape};
  });
  return out;
}

int32_t rwocc_test_throw(int32_t kind) {
  return fenced(RWOCC_INTERNAL, nullptr, [&]() {
    if (kind == 0) throw Standard_Failure("deliberate");
    if (kind == 1) throw std::runtime_error("deliberate");
    throw 42;
  });
}

} // extern "C"
