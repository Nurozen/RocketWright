/* The C ABI of RocketWright's exact-solid kernel (R9.8), millimetres.
 *
 * Six calls: build a solid from a serialised program, check it, measure it,
 * write it as STEP, read STEP back, free it. Nothing here names the kernel
 * behind it, so another one can implement the same header.
 *
 * The program is the byte format `rw_solid::brep` documents, at the version
 * its `BREP_VERSION` names. The kernel executes it and decides nothing: which
 * curve a segment is, which way it runs and how a spline is fitted are all in
 * the bytes.
 *
 * Rules for every call:
 * - No C++ exception leaves a call. A call that returns a pointer returns
 *   null on failure; a call that returns int32_t returns RWOCC_OK or the
 *   failure's code. The detail is then in rwocc_last_error().
 * - The kernel keeps state for the whole process and nothing here locks:
 *   the caller runs one call at a time, process-wide.
 * - Nothing is written to stdout or stderr.
 */
#ifndef RWOCC_H
#define RWOCC_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* A built or read shape. Usually one solid; rwocc_check tells. */
typedef struct RwSolid RwSolid;

/* What failed. */
enum {
  RWOCC_OK = 0,
  /* The bytes are not a program this kernel runs: wrong magic or version, an
   * unknown record, a payload of the wrong size, an operand that is not on
   * the stack. Nothing was built. */
  RWOCC_PROGRAM = 1,
  /* A record of the program could not be built: a wire that does not close
   * or crosses itself, a sweep or a boolean the kernel could not finish. */
  RWOCC_GEOMETRY = 2,
  /* A fitted spline strays from one of its check points by more than the
   * segment's tolerance. */
  RWOCC_SPLINE_FIT = 3,
  /* The volume integration did not converge, or the shape has no extent. */
  RWOCC_MEASURE = 4,
  /* The shape could not be written as STEP. */
  RWOCC_WRITE = 5,
  /* The bytes are not a STEP file, or hold no shape. */
  RWOCC_READ = 6,
  /* Anything else, including a null argument. */
  RWOCC_INTERNAL = 7
};

/* RwError.record when the failure belongs to no record of a program. */
#define RWOCC_NO_RECORD UINT32_MAX

/* The failure of the last call on this thread. The strings are UTF-8, never
 * null, and live until the next call on this thread. */
typedef struct RwError {
  int32_t code;
  /* Index of the program record that failed, or RWOCC_NO_RECORD. */
  uint32_t record;
  const char* message;
  /* The tree node and the component of the last mark record at or before
   * the failing record; empty when there is none. */
  const char* node;
  const char* component;
} RwError;

/* Faces by surface type, in this order: plane, cylinder, cone, sphere,
 * torus, B-spline, Bezier, surface of revolution, surface of extrusion,
 * offset surface, anything else. */
#define RWOCC_SURFACE_KINDS 11

/* Topology of a shape. Every count is of distinct sub-shapes. */
typedef struct RwCheck {
  /* 1 when the kernel's own validity check passes. */
  uint32_t valid;
  /* 1 when there is at least one shell and none has a free boundary. */
  uint32_t closed;
  uint32_t solids;
  /* Shells over all solids, and any shell outside a solid. */
  uint32_t shells;
  uint32_t faces;
  uint32_t edges;
  /* Edges used by one face only: 0 for a watertight shape. */
  uint32_t free_edges;
  /* Edges used by faces more than twice: 0 for a manifold shape. */
  uint32_t nonmanifold_edges;
  uint32_t surfaces[RWOCC_SURFACE_KINDS];
} RwCheck;

/* Volume and exact bounding box. */
typedef struct RwMeasure {
  double volume;
  /* The relative error the adaptive integration reached. */
  double volume_error;
  double min[3];
  double max[3];
} RwMeasure;

/* What a STEP file says about itself. Every field is written on every call,
 * so the bytes depend on the shape and these strings alone. A null string is
 * written empty. The file is AP214 in millimetres with one product. */
typedef struct RwStepHeader {
  const char* name;               /* FILE_NAME.name */
  const char* timestamp;          /* FILE_NAME.time_stamp */
  const char* author;
  const char* organization;
  const char* preprocessor;       /* FILE_NAME.preprocessor_version */
  const char* originating_system;
  const char* authorisation;
  const char* product;            /* PRODUCT.id and PRODUCT.name */
} RwStepHeader;

/* Runs a program and returns the one solid it leaves, or null. On failure
 * the error names the record and the node it is marked with. */
RwSolid* rwocc_build(const uint8_t* program, size_t len);

/* Fills `out`, and writes the shell count of each solid, in the kernel's
 * order, to `shells_per_solid`: at most `cap` entries, `out->solids` of them
 * exist. `shells_per_solid` may be null when `cap` is 0. */
int32_t rwocc_check(const RwSolid* solid, RwCheck* out, uint32_t* shells_per_solid, size_t cap);

/* Volume by adaptive integration to the relative error `eps` (> 0), and the
 * bounding box. Fails when the integration reports failure. */
int32_t rwocc_measure(const RwSolid* solid, double eps, RwMeasure* out);

/* The shape as the bytes of a STEP file. Free `*out` with rwocc_bytes_free. */
int32_t rwocc_write_step(const RwSolid* solid, const RwStepHeader* header, uint8_t** out, size_t* len);

/* The shape a STEP file holds, or null. Nothing the file says is repaired:
 * the reader only adds what a kernel needs and STEP does not hold (an edge
 * at a pole, curves in each face's parameters). */
RwSolid* rwocc_read_step(const uint8_t* bytes, size_t len);

/* Null is allowed. */
void rwocc_free(RwSolid* solid);

/* Support. */
const RwError* rwocc_last_error(void);
void rwocc_bytes_free(uint8_t* bytes);
/* The kernel's name and version, such as "OpenCascade 8.0.2". */
const char* rwocc_kernel(void);
/* Test hook: throws inside the shim, to prove nothing unwinds out of it.
 * kind: 0 a kernel failure, 1 a std::exception, anything else a bare value. */
int32_t rwocc_test_throw(int32_t kind);

#ifdef __cplusplus
}
#endif

#endif /* RWOCC_H */
