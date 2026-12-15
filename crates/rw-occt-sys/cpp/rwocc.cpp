// A C ABI over OpenCascade for RocketWright's STEP export (R9.8), millimetres.
//
// Every entry point catches every C++ exception (R9.6): a failure returns null
// or nonzero and leaves a message for rwocc_last_error(), per thread. Nothing
// here is thread-safe beyond that; the Rust wrapper serialises the calls.
//
// Written against OpenCascade's public headers and reference documentation.
#include <APIHeaderSection_MakeHeader.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <BRepAlgoAPI_BooleanOperation.hxx>
#include <BRepAlgoAPI_Common.hxx>
#include <BRepAlgoAPI_Cut.hxx>
#include <BRepAlgoAPI_Fuse.hxx>
#include <BRepBndLib.hxx>
#include <BRepBuilderAPI_MakeEdge.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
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
#include <Geom_BSplineCurve.hxx>
#include <Geom_BezierCurve.hxx>
#include <Message.hxx>
#include <Message_Messenger.hxx>
#include <NCollection_Array1.hxx>
#include <NCollection_HArray1.hxx>
#include <NCollection_IndexedMap.hxx>
#include <NCollection_List.hxx>
#include <STEPControl_Reader.hxx>
#include <STEPControl_Writer.hxx>
#include <ShapeCustom.hxx>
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
#include <TopoDS_Wire.hxx>
#include <gp_Ax1.hxx>
#include <gp_Circ.hxx>
#include <gp_Pln.hxx>
#include <gp_Trsf.hxx>

#include <cstdlib>
#include <cstring>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

struct RwShape {
  TopoDS_Shape s;
};

// A planar sketch: a frame (origin, u, v) and loops of edges. The first loop
// is the outer boundary, the rest are holes.
struct RwProfile {
  gp_Pnt o;
  gp_Vec u, v;
  std::vector<std::vector<TopoDS_Edge>> loops;
  gp_Pnt at(double a, double b) const { return o.Translated(u * a + v * b); }
};

struct RwStepOptions {
  int schema;                      // 203, 214 or 242
  const char* name;                // FILE_NAME.name
  const char* timestamp;           // FILE_NAME.time_stamp
  const char* author;
  const char* organization;
  const char* preprocessor;
  const char* originating_system;
  const char* authorisation;
  const char* product_name;        // PRODUCT.id and PRODUCT.name
  int revolution_to_bspline;       // write SURFACE_OF_REVOLUTION faces as NURBS
};

typedef NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> ShapeMap;

static thread_local std::string g_err;

// Runs f; on any exception records the message and returns a zero value.
template <class F> static auto guard(F f) -> decltype(f()) {
  g_err.clear();
  try {
    return f();
  } catch (const Standard_Failure& e) {
    g_err = std::string("OCCT ") + e.ExceptionType() + ": " + (e.what() ? e.what() : "");
  } catch (const std::exception& e) {
    g_err = std::string("C++ ") + e.what();
  } catch (...) {
    g_err = "unknown C++ exception";
  }
  if (g_err.empty()) g_err = "unknown failure";
  return decltype(f())();
}

// For the calls that return a status: 0 on success, 1 on failure.
template <class F> static int status(F f) {
  guard([&]() { f(); return 0; });
  return g_err.empty() ? 0 : 1;
}

static RwShape* wrap(const TopoDS_Shape& s) {
  if (s.IsNull()) throw std::runtime_error("null shape");
  return new RwShape{s};
}

static occ::handle<TCollection_HAsciiString> hs(const char* s) {
  return new TCollection_HAsciiString(s ? s : "");
}

static TopoDS_Wire wire_of(const std::vector<TopoDS_Edge>& edges) {
  BRepBuilderAPI_MakeWire mw;
  for (const auto& e : edges) mw.Add(e);
  if (!mw.IsDone()) throw std::runtime_error("profile loop is not a connected wire");
  if (!mw.Wire().Closed()) throw std::runtime_error("profile loop is not closed");
  return mw.Wire();
}

static double face_area(const TopoDS_Face& f) {
  GProp_GProps g;
  BRepGProp::SurfaceProperties(f, g);
  return g.Mass();
}

// The profile's face with its normal along u x v, whichever way each loop was
// drawn: the outer loop is turned counter-clockwise and each hole clockwise.
static TopoDS_Face face_of(const RwProfile* p) {
  gp_Pln pln(gp_Ax3(p->o, gp_Dir(p->u.Crossed(p->v)), gp_Dir(p->u)));
  TopoDS_Wire outer = wire_of(p->loops.at(0));
  if (face_area(BRepBuilderAPI_MakeFace(pln, outer, true).Face()) <= 0) outer.Reverse();
  BRepBuilderAPI_MakeFace mf(pln, outer, true);
  if (!mf.IsDone()) throw std::runtime_error("outer loop does not bound a face");
  for (size_t i = 1; i < p->loops.size(); i++) {
    if (p->loops[i].empty()) continue;
    TopoDS_Wire hole = wire_of(p->loops[i]);
    if (face_area(BRepBuilderAPI_MakeFace(pln, hole, true).Face()) > 0) hole.Reverse();
    mf.Add(hole);
  }
  TopoDS_Face f = mf.Face();
  if (!BRepCheck_Analyzer(f).IsValid())
    throw std::runtime_error("profile face is invalid (self-intersecting loop, or loops touch or cross)");
  return f;
}

extern "C" {

const char* rwocc_last_error() { return g_err.c_str(); }
const char* rwocc_occt_version() { return OCC_VERSION_COMPLETE; }

// Removes OpenCascade's default printers, once per process, so it writes
// nothing to stdout or stderr (F12).
void rwocc_init() {
  guard([&]() { Message::DefaultMessenger()->ChangePrinters().Clear(); return 0; });
}

void rwocc_shape_free(RwShape* s) { delete s; }
void rwocc_profile_free(RwProfile* p) { delete p; }
void rwocc_bytes_free(unsigned char* b) { std::free(b); }

// frame: origin (3), u axis (3), v axis (3).
RwProfile* rwocc_profile_new(const double* f) {
  return guard([&]() {
    auto* p = new RwProfile{gp_Pnt(f[0], f[1], f[2]), gp_Vec(f[3], f[4], f[5]), gp_Vec(f[6], f[7], f[8]), {}};
    p->loops.emplace_back();
    return p;
  });
}

// Starts the next loop (a hole).
int rwocc_profile_loop(RwProfile* p) {
  return status([&]() { p->loops.emplace_back(); });
}

int rwocc_profile_line(RwProfile* p, double u0, double v0, double u1, double v1) {
  return status([&]() {
    p->loops.back().push_back(BRepBuilderAPI_MakeEdge(p->at(u0, v0), p->at(u1, v1)).Edge());
  });
}

// A circular arc from (u0, v0) through (um, vm) to (u1, v1). The curve runs
// in that direction; the wire turns the edge as the loop needs (R9.4).
int rwocc_profile_arc(RwProfile* p, double u0, double v0, double um, double vm, double u1, double v1) {
  return status([&]() {
    GC_MakeArcOfCircle arc(p->at(u0, v0), p->at(um, vm), p->at(u1, v1));
    if (!arc.IsDone()) throw std::runtime_error("arc through collinear points");
    p->loops.back().push_back(BRepBuilderAPI_MakeEdge(arc.Value()).Edge());
  });
}

// An interpolating cubic B-spline through n points; params (nullable) gives
// each point's parameter.
int rwocc_profile_spline(RwProfile* p, const double* uv, const double* params, int n) {
  return status([&]() {
    if (n < 2) throw std::runtime_error("a spline needs at least two points");
    occ::handle<NCollection_HArray1<gp_Pnt>> pts = new NCollection_HArray1<gp_Pnt>(1, n);
    for (int i = 0; i < n; i++) pts->SetValue(i + 1, p->at(uv[2 * i], uv[2 * i + 1]));
    occ::handle<Geom_BSplineCurve> curve;
    if (params) {
      occ::handle<NCollection_HArray1<double>> par = new NCollection_HArray1<double>(1, n);
      for (int i = 0; i < n; i++) par->SetValue(i + 1, params[i]);
      GeomAPI_Interpolate it(pts, par, false, 1e-9);
      it.Perform();
      if (!it.IsDone()) throw std::runtime_error("spline interpolation failed");
      curve = it.Curve();
    } else {
      GeomAPI_Interpolate it(pts, false, 1e-9);
      it.Perform();
      if (!it.IsDone()) throw std::runtime_error("spline interpolation failed");
      curve = it.Curve();
    }
    p->loops.back().push_back(BRepBuilderAPI_MakeEdge(curve).Edge());
  });
}

// A Bezier curve of degree n - 1 with the n given poles.
int rwocc_profile_bezier(RwProfile* p, const double* uv, int n) {
  return status([&]() {
    if (n < 2 || n > Geom_BezierCurve::MaxDegree() + 1) throw std::runtime_error("Bezier pole count out of range");
    NCollection_Array1<gp_Pnt> poles(1, n);
    for (int i = 0; i < n; i++) poles.SetValue(i + 1, p->at(uv[2 * i], uv[2 * i + 1]));
    occ::handle<Geom_BezierCurve> curve = new Geom_BezierCurve(poles);
    p->loops.back().push_back(BRepBuilderAPI_MakeEdge(curve).Edge());
  });
}

// A full circle as one loop.
int rwocc_profile_circle(RwProfile* p, double uc, double vc, double r) {
  return status([&]() {
    gp_Ax2 ax(p->at(uc, vc), gp_Dir(p->u.Crossed(p->v)), gp_Dir(p->u));
    p->loops.back().push_back(BRepBuilderAPI_MakeEdge(gp_Circ(ax, r)).Edge());
  });
}

// The profile swept h along its normal u x v.
RwShape* rwocc_extrude(const RwProfile* p, double h) {
  return guard([&]() {
    gp_Vec n = p->u.Crossed(p->v);
    n.Normalize();
    return wrap(BRepPrimAPI_MakePrism(face_of(p), n * h).Shape());
  });
}

// ax: a point on the axis (3) and its direction (3).
RwShape* rwocc_revolve(const RwProfile* p, const double* ax, double angle) {
  return guard([&]() {
    BRepPrimAPI_MakeRevol r(face_of(p), gp_Ax1(gp_Pnt(ax[0], ax[1], ax[2]), gp_Dir(ax[3], ax[4], ax[5])), angle);
    if (!r.IsDone()) throw std::runtime_error("revolve did not complete");
    return wrap(r.Shape());
  });
}

// A solid through the outer loops of n sections, in order.
RwShape* rwocc_loft(const RwProfile* const* sections, int n, int ruled) {
  return guard([&]() {
    BRepOffsetAPI_ThruSections loft(true, ruled != 0, 1e-7);
    for (int i = 0; i < n; i++) loft.AddWire(wire_of(sections[i]->loops.at(0)));
    loft.Build();
    if (!loft.IsDone()) throw std::runtime_error("loft did not complete");
    return wrap(loft.Shape());
  });
}

// m: a 3 x 4 row-major rigid transform.
RwShape* rwocc_transform(const RwShape* s, const double* m) {
  return guard([&]() {
    gp_Trsf t;
    t.SetValues(m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], m[9], m[10], m[11]);
    return wrap(BRepBuilderAPI_Transform(s->s, t, true).Shape());
  });
}

// op: 0 union, 1 difference, 2 intersection. Faces of the result that lie on
// one surface are merged (R9.3).
RwShape* rwocc_boolean(int op, const RwShape* a, const RwShape* const* tools, int n) {
  return guard([&]() {
    NCollection_List<TopoDS_Shape> args, tl;
    args.Append(a->s);
    for (int i = 0; i < n; i++) tl.Append(tools[i]->s);
    BRepAlgoAPI_Fuse fuse;
    BRepAlgoAPI_Cut cut;
    BRepAlgoAPI_Common common;
    BRepAlgoAPI_BooleanOperation* b = &common;
    if (op == 0) b = &fuse;
    if (op == 1) b = &cut;
    b->SetArguments(args);
    b->SetTools(tl);
    b->SetRunParallel(false);
    b->SetNonDestructive(true);
    b->Build();
    if (b->HasErrors()) {
      std::ostringstream os;
      b->DumpErrors(os);
      throw std::runtime_error("boolean failed: " + os.str());
    }
    ShapeUpgrade_UnifySameDomain unify(b->Shape(), true, true, false);
    unify.Build();
    return wrap(unify.Shape());
  });
}

// out (8): valid, solids, shells, faces, edges (each unique), closed (at
// least one shell and none with a free boundary), free edges (used by one
// face), non-manifold edges (used by faces more than twice).
// surfaces (11): faces by surface type, in the order plane, cylinder, cone,
// sphere, torus, B-spline, Bezier, revolution, extrusion, offset, other.
int rwocc_census(const RwShape* s, int* out, int* surfaces) {
  return status([&]() {
    ShapeMap solids, shells, faces, edges;
    TopExp::MapShapes(s->s, TopAbs_SOLID, solids);
    TopExp::MapShapes(s->s, TopAbs_SHELL, shells);
    TopExp::MapShapes(s->s, TopAbs_FACE, faces);
    TopExp::MapShapes(s->s, TopAbs_EDGE, edges);
    out[0] = BRepCheck_Analyzer(s->s).IsValid() ? 1 : 0;
    out[1] = solids.Extent();
    out[2] = shells.Extent();
    out[3] = faces.Extent();
    out[4] = edges.Extent();
    bool closed = shells.Extent() > 0;
    for (int i = 1; i <= shells.Extent(); i++) closed = closed && BRep_Tool::IsClosed(shells.FindKey(i));
    out[5] = closed ? 1 : 0;

    // Every use of an edge by a face; a seam is used twice by its own face.
    ShapeMap used;
    std::vector<int> uses;
    for (int i = 0; i < 11; i++) surfaces[i] = 0;
    for (int i = 1; i <= faces.Extent(); i++) {
      const TopoDS_Face& face = TopoDS::Face(faces.FindKey(i));
      for (TopExp_Explorer ex(face, TopAbs_EDGE); ex.More(); ex.Next()) {
        size_t k = static_cast<size_t>(used.Add(ex.Current()));
        if (uses.size() < k) uses.resize(k, 0);
        uses[k - 1]++;
      }
      int slot = 10;
      switch (BRepAdaptor_Surface(face, false).GetType()) {
        case GeomAbs_Plane: slot = 0; break;
        case GeomAbs_Cylinder: slot = 1; break;
        case GeomAbs_Cone: slot = 2; break;
        case GeomAbs_Sphere: slot = 3; break;
        case GeomAbs_Torus: slot = 4; break;
        case GeomAbs_BSplineSurface: slot = 5; break;
        case GeomAbs_BezierSurface: slot = 6; break;
        case GeomAbs_SurfaceOfRevolution: slot = 7; break;
        case GeomAbs_SurfaceOfExtrusion: slot = 8; break;
        case GeomAbs_OffsetSurface: slot = 9; break;
        default: slot = 10; break;
      }
      surfaces[slot]++;
    }
    int free_edges = 0, nonmanifold = 0;
    for (size_t k = 0; k < uses.size(); k++) {
      if (uses[k] == 1 && !BRep_Tool::Degenerated(TopoDS::Edge(used.FindKey(static_cast<int>(k) + 1)))) free_edges++;
      if (uses[k] > 2) nonmanifold++;
    }
    out[6] = free_edges;
    out[7] = nonmanifold;
  });
}

// out (7): volume, then the exact bounding box (xmin, ymin, zmin, xmax, ymax,
// zmax). eps > 0 asks for adaptive integration to that relative error (F17);
// eps <= 0 uses the fixed-order rule, which under-reads spline faces.
int rwocc_props(const RwShape* s, double eps, double* out) {
  return status([&]() {
    GProp_GProps g;
    if (eps > 0) {
      if (BRepGProp::VolumePropertiesGK(s->s, g, eps, true, true) < 0) throw std::runtime_error("adaptive volume integration failed");
    } else {
      BRepGProp::VolumeProperties(s->s, g, true);
    }
    out[0] = g.Mass();
    Bnd_Box box;
    BRepBndLib::AddOptimal(s->s, box, false, false);
    if (box.IsVoid()) throw std::runtime_error("empty bounding box");
    gp_Pnt a = box.CornerMin(), b = box.CornerMax();
    out[1] = a.X(); out[2] = a.Y(); out[3] = a.Z();
    out[4] = b.X(); out[5] = b.Y(); out[6] = b.Z();
  });
}

// Writes the shape as one STEP product, millimetres. The bytes depend only on
// the shape and the options: the header and the product's id and name are set
// on every write, since OpenCascade's defaults hold the clock and a counter
// that lives as long as the process (F13). Free *out with rwocc_bytes_free.
int rwocc_write_step(const RwShape* s, const RwStepOptions* o, unsigned char** out, size_t* len) {
  return status([&]() {
    TopoDS_Shape shape = s->s;
    if (o->revolution_to_bspline) shape = ShapeCustom::ConvertToBSpline(shape, false, true, false, false);
    STEPControl_Writer w;
    DESTEP_Parameters params;
    params.InitFromStatic();
    params.WriteSchema = o->schema == 203   ? DESTEP_Parameters::WriteMode_StepSchema_AP203
                         : o->schema == 242 ? DESTEP_Parameters::WriteMode_StepSchema_AP242DIS
                                            : DESTEP_Parameters::WriteMode_StepSchema_AP214IS;
    params.WriteUnit = UnitsMethods_LengthUnit_Millimeter;
    if (o->product_name) params.WriteProductName = o->product_name;
    if (w.Transfer(shape, STEPControl_AsIs, params, true) != IFSelect_RetDone) throw std::runtime_error("STEP transfer failed");
    occ::handle<StepData_StepModel> model = w.Model();
    for (int i = 1; i <= model->NbEntities(); i++) {
      occ::handle<StepBasic_Product> prod = occ::handle<StepBasic_Product>::DownCast(model->Value(i));
      if (!prod.IsNull()) {
        prod->SetId(hs(o->product_name));
        prod->SetName(hs(o->product_name));
      }
    }
    APIHeaderSection_MakeHeader h(model);
    h.SetName(hs(o->name));
    h.SetTimeStamp(hs(o->timestamp));
    h.SetAuthorValue(1, hs(o->author));
    h.SetOrganizationValue(1, hs(o->organization));
    h.SetPreprocessorVersion(hs(o->preprocessor));
    h.SetOriginatingSystem(hs(o->originating_system));
    h.SetAuthorisation(hs(o->authorisation));
    std::ostringstream os;
    if (w.WriteStream(os) != IFSelect_RetDone) throw std::runtime_error("STEP write failed");
    std::string str = os.str();
    unsigned char* bytes = static_cast<unsigned char*>(std::malloc(str.size() ? str.size() : 1));
    if (!bytes) throw std::runtime_error("out of memory");
    std::memcpy(bytes, str.data(), str.size());
    *out = bytes;
    *len = str.size();
  });
}

RwShape* rwocc_read_step(const unsigned char* data, size_t len) {
  return guard([&]() {
    std::istringstream is(std::string(reinterpret_cast<const char*>(data), len));
    STEPControl_Reader r;
    if (r.ReadStream("mem", is) != IFSelect_RetDone) throw std::runtime_error("STEP read failed");
    r.TransferRoots();
    if (r.NbShapes() < 1) throw std::runtime_error("STEP file holds no shape");
    return wrap(r.OneShape());
  });
}

// Test hook: throws inside the shim, to prove nothing unwinds into Rust.
// kind: 0 an OpenCascade failure, 1 a std::exception, anything else an int.
int rwocc_test_throw(int kind) {
  return status([&]() {
    if (kind == 0) throw Standard_Failure("deliberate");
    if (kind == 1) throw std::runtime_error("deliberate");
    throw 42;
  });
}

} // extern "C"
