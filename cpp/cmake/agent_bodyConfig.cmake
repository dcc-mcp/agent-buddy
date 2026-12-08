include("${CMAKE_CURRENT_LIST_DIR}/agent_bodyTargets.cmake")
# Forward the legacy names to the installed v2 target, as in add_subdirectory.
foreach(_target IN ITEMS agent_buddy agent_buddy::agent_buddy)
  if(NOT TARGET ${_target})
    add_library(${_target} INTERFACE IMPORTED)
    set_property(TARGET ${_target} PROPERTY INTERFACE_LINK_LIBRARIES agent_body::agent_body)
  endif()
endforeach()
